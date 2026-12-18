//! WASAPI capture (system audio via loopback, or microphone) → 48 kHz stereo f32.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::core::GUID;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED};

pub const RATE: u32 = 48_000;
/// Keep at most this much unread audio per source (stereo samples × 2).
const MAX_BACKLOG: usize = RATE as usize * 2;

const SUBTYPE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
const SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);

/// A running capture; interleaved stereo f32 at 48 kHz accumulates in `buf`.
pub struct Source {
    pub buf: Arc<Mutex<VecDeque<f32>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Source {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[derive(Clone, Copy)]
enum Sample {
    F32,
    I16,
    I32,
}

struct Format {
    rate: u32,
    channels: usize,
    sample: Sample,
}

unsafe fn parse_format(p: *const WAVEFORMATEX) -> Result<Format, String> {
    let f = &*p;
    let (rate, channels, bits) = (f.nSamplesPerSec, f.nChannels as usize, f.wBitsPerSample);
    let tag = f.wFormatTag;
    let float = match tag {
        3 => true,
        1 => false,
        0xFFFE => {
            let ext = &*(p as *const WAVEFORMATEXTENSIBLE);
            let sub = ext.SubFormat;
            if sub == SUBTYPE_FLOAT {
                true
            } else if sub == SUBTYPE_PCM {
                false
            } else {
                return Err("不支援的音訊格式".into());
            }
        }
        t => return Err(format!("不支援的音訊格式 0x{t:X}")),
    };
    let sample = match (float, bits) {
        (true, 32) => Sample::F32,
        (false, 16) => Sample::I16,
        (false, 32) => Sample::I32,
        _ => return Err(format!("不支援的取樣位元數 {bits}")),
    };
    Ok(Format { rate, channels: channels.max(1), sample })
}

/// Linear resampler + channel mapper to 48 kHz stereo.
struct Converter {
    fmt: Format,
    step: f64,
    pos: f64,
    prev: (f32, f32),
}

impl Converter {
    fn new(fmt: Format) -> Self {
        let step = fmt.rate as f64 / RATE as f64;
        Self { fmt, step, pos: 0.0, prev: (0.0, 0.0) }
    }

    fn frame(&self, data: &[u8], i: usize) -> (f32, f32) {
        let ch = self.fmt.channels;
        let read = |c: usize| -> f32 {
            let idx = i * ch + c;
            match self.fmt.sample {
                Sample::F32 => f32::from_le_bytes(data[idx * 4..idx * 4 + 4].try_into().unwrap()),
                Sample::I16 => i16::from_le_bytes(data[idx * 2..idx * 2 + 2].try_into().unwrap()) as f32 / 32768.0,
                Sample::I32 => i32::from_le_bytes(data[idx * 4..idx * 4 + 4].try_into().unwrap()) as f32 / 2147483648.0,
            }
        };
        let l = read(0);
        let r = if ch > 1 { read(1) } else { l };
        (l, r)
    }

    /// Convert `frames` source frames (or silence) and append to `out`.
    fn push(&mut self, data: Option<&[u8]>, frames: usize, out: &mut VecDeque<f32>) {
        if self.fmt.rate == RATE {
            for i in 0..frames {
                let (l, r) = data.map(|d| self.frame(d, i)).unwrap_or((0.0, 0.0));
                out.push_back(l);
                out.push_back(r);
            }
            return;
        }
        // pos is relative to the previous chunk's last frame (index -1 → prev).
        while self.pos < frames as f64 {
            let i = self.pos.floor() as isize;
            let t = (self.pos - i as f64) as f32;
            let a = if i < 0 { self.prev } else { data.map(|d| self.frame(d, i as usize)).unwrap_or((0.0, 0.0)) };
            let b = if i + 1 < frames as isize {
                data.map(|d| self.frame(d, (i + 1) as usize)).unwrap_or((0.0, 0.0))
            } else {
                a
            };
            out.push_back(a.0 + (b.0 - a.0) * t);
            out.push_back(a.1 + (b.1 - a.1) * t);
            self.pos += self.step;
        }
        if frames > 0 {
            self.prev = data.map(|d| self.frame(d, frames - 1)).unwrap_or((0.0, 0.0));
        }
        self.pos -= frames as f64;
    }
}

/// Start capturing. `loopback = true` records what the speakers play.
pub fn start(loopback: bool) -> Result<Source, String> {
    let buf = Arc::new(Mutex::new(VecDeque::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<Result<(), String>>();
    let (b2, s2) = (buf.clone(), stop.clone());
    let thread = std::thread::Builder::new()
        .name(if loopback { "macwin-loopback" } else { "macwin-mic" }.into())
        .spawn(move || unsafe {
            if let Err(e) = capture_loop(loopback, &b2, &s2, &tx) {
                let _ = tx.send(Err(e));
            }
        })
        .map_err(|e| e.to_string())?;
    match rx.recv_timeout(Duration::from_secs(3)) {
        Ok(Ok(())) => Ok(Source { buf, stop, thread: Some(thread) }),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("音訊裝置沒有回應".into()),
    }
}

unsafe fn capture_loop(
    loopback: bool,
    buf: &Mutex<VecDeque<f32>>,
    stop: &AtomicBool,
    ready: &mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    let e = |x: windows::core::Error| x.message().to_string();
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(e)?;
    let dev = en
        .GetDefaultAudioEndpoint(if loopback { eRender } else { eCapture }, eConsole)
        .map_err(|_| if loopback { "找不到播放裝置".to_string() } else { "找不到麥克風".to_string() })?;
    let client: IAudioClient = dev.Activate(CLSCTX_ALL, None).map_err(e)?;
    let pwfx = client.GetMixFormat().map_err(e)?;
    let fmt = parse_format(pwfx);
    let flags = if loopback { AUDCLNT_STREAMFLAGS_LOOPBACK } else { 0 };
    let init = client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 2_000_000, 0, pwfx, None);
    let block = (*pwfx).nBlockAlign as usize;
    CoTaskMemFree(Some(pwfx as *const _));
    let fmt = fmt?;
    init.map_err(e)?;
    let cap: IAudioCaptureClient = client.GetService().map_err(e)?;
    client.Start().map_err(e)?;
    let _ = ready.send(Ok(()));

    let mut conv = Converter::new(fmt);
    let mut local = VecDeque::new();
    while !stop.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(8));
        loop {
            let n = cap.GetNextPacketSize().unwrap_or(0);
            if n == 0 {
                break;
            }
            let mut data = std::ptr::null_mut();
            let mut frames = 0u32;
            let mut f = 0u32;
            if cap.GetBuffer(&mut data, &mut frames, &mut f, None, None).is_err() {
                break;
            }
            let silent = f & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null();
            let bytes = (!silent).then(|| std::slice::from_raw_parts(data, frames as usize * block));
            conv.push(bytes, frames as usize, &mut local);
            let _ = cap.ReleaseBuffer(frames);
        }
        if !local.is_empty() {
            let mut b = buf.lock().unwrap();
            b.extend(local.drain(..));
            let extra = b.len().saturating_sub(MAX_BACKLOG);
            b.drain(..extra);
        }
    }
    let _ = client.Stop();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_44k_resamples_to_stereo_48k() {
        let mut c = Converter::new(Format { rate: 44_100, channels: 1, sample: Sample::I16 });
        let data: Vec<u8> = (0..4410i16).flat_map(|_| 16384i16.to_le_bytes()).collect();
        let mut out = VecDeque::new();
        c.push(Some(&data), 4410, &mut out);
        let frames = out.len() / 2;
        assert!((4795..=4805).contains(&frames), "{frames}");
        assert!((out[100] - 0.5).abs() < 1e-3 && (out[101] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn native_rate_passthrough() {
        let mut c = Converter::new(Format { rate: RATE, channels: 2, sample: Sample::F32 });
        let data: Vec<u8> = [0.25f32, -0.5].iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut out = VecDeque::new();
        c.push(Some(&data), 1, &mut out);
        assert_eq!(out, [0.25, -0.5]);
    }
}
