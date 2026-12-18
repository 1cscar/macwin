//! MacWin recorder — WGC frames → Media Foundation hardware encoder → MP4.
//!
//! One thread owns everything (D3D device, capture session, sink writer):
//! it polls the frame pool, rate-limits to `fps`, repeats the last frame when
//! the screen is static, and mixes WASAPI audio on a shared QPC clock.

pub mod audio;
pub mod clicks;
mod writer;

use macwin_screenshot::image::Rect;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::{factory, Interface};
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, HMONITOR, MONITOR_DEFAULTTONEAREST};
use windows::Win32::Media::MediaFoundation::{MFShutdown, MFStartup};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EncoderPreset {
    H264,
    Hevc,
    Av1,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordingConfig {
    pub encoder: EncoderPreset,
    pub fps: u32,
    pub mic: bool,
    pub system_audio: bool,
    /// Show a ripple at every mouse click (visible on screen and in the video).
    pub show_clicks: bool,
    /// "Desktop" / "Videos" or an absolute folder.
    pub save_dir: String,
}

impl Default for RecordingConfig {
    fn default() -> Self {
        Self {
            encoder: EncoderPreset::H264,
            fps: 30,
            mic: false,
            system_audio: true,
            show_clicks: false,
            save_dir: "Desktop".into(),
        }
    }
}

/// What to record.
#[derive(Debug, Clone, Copy)]
pub enum Target {
    /// The monitor under the mouse.
    Screen,
    /// A virtual-screen rectangle (clipped to the monitor containing its centre).
    Region(Rect),
}

#[derive(Debug, Clone, Serialize)]
pub struct RecordingInfo {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub hardware: bool,
    pub warnings: Vec<String>,
}

/// A recording in progress. Call [`Recording::stop`] to finalize the file.
pub struct Recording {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<(), String>>>,
    started: Instant,
    pub info: RecordingInfo,
}

impl Recording {
    pub fn start(target: Target, cfg: &RecordingConfig, out: PathBuf) -> Result<Recording, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let (s2, cfg2) = (stop.clone(), cfg.clone());
        let thread = std::thread::Builder::new()
            .name("macwin-record".into())
            .spawn(move || record_thread(target, cfg2, out, s2, tx))
            .map_err(|e| e.to_string())?;
        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(info)) => Ok(Recording { stop, thread: Some(thread), started: Instant::now(), info }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => Err("錄影啟動逾時".into()),
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// Stop and finalize. Returns the MP4 path.
    pub fn stop(mut self) -> Result<PathBuf, String> {
        self.stop.store(true, Ordering::Release);
        match self.thread.take().map(|t| t.join()) {
            Some(Ok(Ok(()))) => Ok(PathBuf::from(&self.info.path)),
            Some(Ok(Err(e))) => Err(e),
            _ => Err("錄影執行緒異常結束".into()),
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn qpc_100ns() -> i64 {
    unsafe {
        let mut c = 0i64;
        let mut f = 0i64;
        let _ = QueryPerformanceCounter(&mut c);
        let _ = QueryPerformanceFrequency(&mut f);
        ((c as i128 * 10_000_000) / f.max(1) as i128) as i64
    }
}

struct Gpu {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    winrt: IDirect3DDevice,
}

unsafe fn gpu() -> windows::core::Result<Gpu> {
    let mut device = None;
    let mut ctx = None;
    D3D11CreateDevice(
        None,
        D3D_DRIVER_TYPE_HARDWARE,
        None,
        D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
        None,
        D3D11_SDK_VERSION,
        Some(&mut device),
        None,
        Some(&mut ctx),
    )?;
    let device: ID3D11Device = device.unwrap();
    // The encoder uses the device from its own threads.
    if let Ok(mt) = device.cast::<ID3D11Multithread>() {
        let _ = mt.SetMultithreadProtected(true);
    }
    let winrt: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)?.cast()?;
    Ok(Gpu { device, ctx: ctx.unwrap(), winrt })
}

fn monitor_for(target: Target) -> (HMONITOR, Rect) {
    let p = match target {
        Target::Screen => {
            let mut p = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut p);
            }
            p
        }
        Target::Region(r) => POINT { x: r.x + r.w / 2, y: r.y + r.h / 2 },
    };
    let h = unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) };
    let rect = macwin_screenshot::capture::monitors()
        .into_iter()
        .find(|(m, _)| *m == h)
        .map(|(_, r)| r)
        .unwrap_or(Rect { x: 0, y: 0, w: 1920, h: 1080 });
    (h, rect)
}

fn new_frame_texture(device: &ID3D11Device, w: u32, h: u32) -> windows::core::Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut t = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut t))? };
    Ok(t.unwrap())
}

fn record_thread(
    target: Target,
    cfg: RecordingConfig,
    out: PathBuf,
    stop: Arc<AtomicBool>,
    ready: mpsc::Sender<Result<RecordingInfo, String>>,
) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
        if let Err(e) = MFStartup(0x0002_0070, 0) {
            let _ = ready.send(Err(format!("Media Foundation 無法啟動：{e}")));
            return Ok(());
        }
    }
    let result = run(target, &cfg, &out, &stop, &ready);
    unsafe {
        let _ = MFShutdown();
    }
    if let Err(e) = &result {
        // If start-up already failed, `ready` carries the error instead.
        let _ = ready.send(Err(e.clone()));
    }
    result
}

fn run(
    target: Target,
    cfg: &RecordingConfig,
    out: &Path,
    stop: &AtomicBool,
    ready: &mpsc::Sender<Result<RecordingInfo, String>>,
) -> Result<(), String> {
    let err = |e: windows::core::Error| e.message().to_string();
    let (hmon, mon) = monitor_for(target);
    // Area inside the monitor, even-sized for the encoder.
    let area = match target {
        Target::Screen => mon,
        Target::Region(r) => r.intersect(&mon).ok_or("選取範圍不在螢幕上")?,
    };
    let (w, h) = ((area.w as u32 & !1).max(64), (area.h as u32 & !1).max(64));
    let src_box = D3D11_BOX {
        left: (area.x - mon.x) as u32,
        top: (area.y - mon.y) as u32,
        front: 0,
        right: (area.x - mon.x) as u32 + w,
        bottom: (area.y - mon.y) as u32 + h,
        back: 1,
    };

    let g = unsafe { gpu().map_err(|e| format!("D3D11：{}", err(e)))? };
    // WGC when possible; GDI polling otherwise (older Windows, or WGC refused).
    let wgc = (|| -> windows::core::Result<_> {
        let item: GraphicsCaptureItem =
            unsafe { factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForMonitor(hmon)? };
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &g.winrt,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            item.Size()?,
        )?;
        let session = pool.CreateCaptureSession(&item)?;
        let _ = session.SetIsBorderRequired(false);
        let _ = session.SetIsCursorCaptureEnabled(true);
        Ok((pool, session))
    })()
    .ok();

    // Audio sources (failures become warnings, recording continues).
    let mut warnings = Vec::new();
    let mut sources = Vec::new();
    for (on, loopback, name) in [(cfg.system_audio, true, "系統聲音"), (cfg.mic, false, "麥克風")] {
        if on {
            match audio::start(loopback) {
                Ok(s) => sources.push(s),
                Err(e) => warnings.push(format!("{name}：{e}")),
            }
        }
    }
    let fps = cfg.fps.clamp(10, 60);
    let writer = writer::Writer::open(out, &g.device, w, h, fps, cfg.encoder, !sources.is_empty())?;
    if let Some((_, session)) = &wgc {
        session.StartCapture().map_err(err)?;
    } else {
        warnings.push("Windows.Graphics.Capture 無法使用，改用 GDI 擷取（較耗 CPU）".into());
    }
    let start = qpc_100ns();
    // Drop audio captured before the clock started.
    for s in &sources {
        s.buf.lock().unwrap().clear();
    }
    let _ = ready.send(Ok(RecordingInfo {
        path: out.display().to_string(),
        width: w,
        height: h,
        hardware: writer.is_gpu(),
        warnings,
    }));

    let frame_gap = 10_000_000 / fps as i64;
    let mut last_written: Option<(ID3D11Texture2D, i64)> = None;
    let mut audio_written: i64 = 0; // stereo frames
    let mut mix: Vec<f32> = Vec::new();
    let mut fail: Option<String> = None;

    let mut write_audio = |writer: &writer::Writer, upto_100ns: i64, pad: bool| -> windows::core::Result<()> {
        let target = upto_100ns * audio::RATE as i64 / 10_000_000;
        let need = (target - audio_written).max(0) as usize;
        if need < 480 && !pad {
            return Ok(());
        }
        mix.clear();
        mix.resize(need * 2, 0.0);
        for s in &sources {
            let mut b = s.buf.lock().unwrap();
            let n = (need * 2).min(b.len());
            for (m, v) in mix.iter_mut().zip(b.drain(..n)) {
                *m += v;
            }
        }
        let t = audio_written * 10_000_000 / audio::RATE as i64;
        audio_written += need as i64;
        writer.audio(&mix, t)
    };

    while !stop.load(Ordering::Acquire) && fail.is_none() {
        let mut got = false;
        if wgc.is_none() {
            let now = qpc_100ns() - start;
            if last_written.as_ref().is_none_or(|(_, lt)| now - lt >= frame_gap) {
                got = true;
                let img = macwin_screenshot::capture::gdi_cursor(Rect { x: area.x, y: area.y, w: w as i32, h: h as i32 }, true);
                let res = (|| -> windows::core::Result<ID3D11Texture2D> {
                    let dst = new_frame_texture(&g.device, w, h)?;
                    unsafe { g.ctx.UpdateSubresource(&dst, 0, None, img.bgra.as_ptr() as *const _, w * 4, 0) };
                    writer.video(&g.device, &g.ctx, &dst, now)?;
                    Ok(dst)
                })();
                match res {
                    Ok(tex) => last_written = Some((tex, now)),
                    Err(e) => fail = Some(format!("寫入影格失敗：{}", err(e))),
                }
            }
        }
        while let Some(frame) = wgc.as_ref().and_then(|(pool, _)| pool.TryGetNextFrame().ok()) {
            got = true;
            let t = frame.SystemRelativeTime().map(|d| d.Duration).unwrap_or_else(|_| qpc_100ns()) - start;
            if t < 0 || last_written.as_ref().is_some_and(|(_, lt)| t - lt < frame_gap) {
                continue;
            }
            let res = (|| -> windows::core::Result<ID3D11Texture2D> {
                let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
                let src: ID3D11Texture2D = unsafe { access.GetInterface()? };
                let dst = new_frame_texture(&g.device, w, h)?;
                unsafe { g.ctx.CopySubresourceRegion(&dst, 0, 0, 0, 0, &src, 0, Some(&src_box)) };
                writer.video(&g.device, &g.ctx, &dst, t)?;
                Ok(dst)
            })();
            match res {
                Ok(tex) => last_written = Some((tex, t)),
                Err(e) => fail = Some(format!("寫入影格失敗：{}", err(e))),
            }
        }
        let now = qpc_100ns() - start;
        // Static screen: WGC sends nothing, so repeat the last frame once a second.
        if let Some((tex, lt)) = &last_written {
            if now - lt > 10_000_000 {
                if let Err(e) = writer.video(&g.device, &g.ctx, tex, now) {
                    fail = Some(err(e));
                }
                last_written = Some((tex.clone(), now));
            }
        }
        if let Err(e) = write_audio(&writer, now - 1_000_000, false) {
            fail = Some(format!("寫入音訊失敗：{}", err(e)));
        }
        if !got {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    let end = qpc_100ns() - start;
    if let Some((tex, lt)) = &last_written {
        if end > *lt {
            let _ = writer.video(&g.device, &g.ctx, tex, end);
        }
    }
    let _ = write_audio(&writer, end, true);
    if let Some((pool, session)) = &wgc {
        let _ = session.Close();
        let _ = pool.Close();
    }
    drop(sources);
    let finished = writer.finish().map_err(|e| format!("無法完成 MP4：{}", err(e)));
    if last_written.is_none() && fail.is_none() {
        return Err("沒有擷取到任何畫面".into());
    }
    match (fail, finished) {
        (Some(f), _) => Err(f),
        (None, r) => r,
    }
}

/// `螢幕錄影 2026-12-19 15.04.05.mp4` in the configured folder.
pub fn output_path(cfg: &RecordingConfig) -> PathBuf {
    let dir = macwin_screenshot::save_dir(&macwin_screenshot::ScreenshotConfig {
        save_dir: cfg.save_dir.clone(),
        ..Default::default()
    });
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let base = format!(
        "螢幕錄影 {:04}-{:02}-{:02} {:02}.{:02}.{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    );
    let mut p = dir.join(format!("{base}.mp4"));
    let mut n = 2;
    while p.exists() {
        p = dir.join(format!("{base} ({n}).mp4"));
        n += 1;
    }
    p
}
