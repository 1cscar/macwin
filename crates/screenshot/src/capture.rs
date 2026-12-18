//! Screen capture: Windows.Graphics.Capture (monitor / window), GDI fallback.

use crate::image::{Image, Rect};
use std::sync::mpsc;
use std::time::Duration;
use windows::core::{factory, Interface, Result as WinResult};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
    D3D11_BIND_FLAG, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE,
    D3D11_MAP_READ, D3D11_RESOURCE_MISC_FLAG, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, EnumDisplayMonitors,
    GetDC, GetDIBits, GetMonitorInfoW, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HDC, HGDIOBJ, HMONITOR, MONITORINFO, SRCCOPY,
};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

/// A snapshot of the whole virtual desktop.
pub struct Desktop {
    /// Virtual-screen rectangle (physical pixels); `image` pixel (0,0) is (bounds.x, bounds.y).
    pub bounds: Rect,
    pub image: Image,
    pub monitors: Vec<(HMONITOR, Rect)>,
}

pub fn init_thread() {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
}

pub fn monitors() -> Vec<(HMONITOR, Rect)> {
    unsafe extern "system" fn cb(h: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> BOOL {
        let v = &mut *(lp.0 as *mut Vec<(HMONITOR, Rect)>);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(h, &mut mi).as_bool() {
            let r = mi.rcMonitor;
            v.push((h, Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }));
        }
        true.into()
    }
    let mut v: Vec<(HMONITOR, Rect)> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

/// Capture every monitor (WGC, GDI fallback per monitor) into one image.
pub fn desktop() -> Desktop {
    let mons = monitors();
    let x0 = mons.iter().map(|m| m.1.x).min().unwrap_or(0);
    let y0 = mons.iter().map(|m| m.1.y).min().unwrap_or(0);
    let x1 = mons.iter().map(|m| m.1.x + m.1.w).max().unwrap_or(1);
    let y1 = mons.iter().map(|m| m.1.y + m.1.h).max().unwrap_or(1);
    let bounds = Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
    let mut image = Image::new(bounds.w as u32, bounds.h as u32);
    for (h, r) in &mons {
        let shot = monitor(*h).ok().filter(|i| i.width as i32 == r.w && i.height as i32 == r.h);
        let shot = shot.unwrap_or_else(|| gdi(*r));
        image.blit(&shot, r.x - x0, r.y - y0);
    }
    Desktop { bounds, image, monitors: mons }
}

pub fn monitor(h: HMONITOR) -> WinResult<Image> {
    let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    let item: GraphicsCaptureItem = unsafe { interop.CreateForMonitor(h)? };
    grab(&item)
}

pub fn window(hwnd: HWND) -> WinResult<Image> {
    let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(hwnd)? };
    grab(&item)
}

fn d3d() -> WinResult<(ID3D11Device, ID3D11DeviceContext, IDirect3DDevice)> {
    unsafe {
        let mut device: Option<ID3D11Device> = None;
        let mut ctx: Option<ID3D11DeviceContext> = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            None,
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut ctx),
        )?;
        let device = device.ok_or_else(windows::core::Error::empty)?;
        let ctx = ctx.ok_or_else(windows::core::Error::empty)?;
        let dxgi: IDXGIDevice = device.cast()?;
        let winrt: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
        Ok((device, ctx, winrt))
    }
}

/// Grab one frame of a capture item as BGRA.
fn grab(item: &GraphicsCaptureItem) -> WinResult<Image> {
    let (device, ctx, winrt) = d3d()?;
    let size = item.Size()?;
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &winrt,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        1,
        size,
    )?;
    let session = pool.CreateCaptureSession(item)?;
    // Windows 11: no yellow border, no cursor (both optional).
    let _ = session.SetIsBorderRequired(false);
    let _ = session.SetIsCursorCaptureEnabled(false);

    let (tx, rx) = mpsc::channel();
    pool.FrameArrived(&TypedEventHandler::new(
        move |p: &Option<Direct3D11CaptureFramePool>, _| {
            if let Some(p) = p {
                if let Ok(f) = p.TryGetNextFrame() {
                    let _ = tx.send(f);
                }
            }
            Ok(())
        },
    ))?;
    session.StartCapture()?;
    let frame = rx
        .recv_timeout(Duration::from_millis(1500))
        .map_err(|_| windows::core::Error::new(windows::core::HRESULT(0x8000_000Eu32 as i32), "capture timeout"))?;

    let content = frame.ContentSize()?;
    let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
    let tex: ID3D11Texture2D = unsafe { access.GetInterface()? };
    let img = unsafe { read_texture(&device, &ctx, &tex, content.Width as u32, content.Height as u32)? };
    let _ = session.Close();
    let _ = pool.Close();
    Ok(img)
}

unsafe fn read_texture(
    device: &ID3D11Device,
    ctx: &ID3D11DeviceContext,
    tex: &ID3D11Texture2D,
    want_w: u32,
    want_h: u32,
) -> WinResult<Image> {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    tex.GetDesc(&mut desc);
    desc.Usage = D3D11_USAGE_STAGING;
    desc.BindFlags = D3D11_BIND_FLAG(0).0 as u32;
    desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    desc.MiscFlags = D3D11_RESOURCE_MISC_FLAG(0).0 as u32;
    let mut staging: Option<ID3D11Texture2D> = None;
    device.CreateTexture2D(&desc, None, Some(&mut staging))?;
    let staging = staging.ok_or_else(windows::core::Error::empty)?;
    ctx.CopyResource(&staging, tex);
    let mut map = D3D11_MAPPED_SUBRESOURCE::default();
    ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
    let w = want_w.min(desc.Width);
    let h = want_h.min(desc.Height);
    let mut img = Image::new(w, h);
    let src = map.pData as *const u8;
    for y in 0..h as usize {
        let row = std::slice::from_raw_parts(src.add(y * map.RowPitch as usize), w as usize * 4);
        img.bgra[y * w as usize * 4..(y + 1) * w as usize * 4].copy_from_slice(row);
    }
    ctx.Unmap(&staging, 0);
    Ok(img)
}

/// GDI BitBlt of a screen rectangle (fallback when WGC is unavailable).
pub fn gdi(r: Rect) -> Image {
    gdi_cursor(r, false)
}

/// GDI capture, optionally drawing the mouse cursor in (for recordings).
pub fn gdi_cursor(r: Rect, cursor: bool) -> Image {
    let mut img = Image::new(r.w.max(1) as u32, r.h.max(1) as u32);
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, r.w, r.h);
        let old = SelectObject(mem, HGDIOBJ(bmp.0));
        let _ = BitBlt(mem, 0, 0, r.w, r.h, screen, r.x, r.y, SRCCOPY | CAPTUREBLT);
        if cursor {
            use windows::Win32::UI::WindowsAndMessaging::{DrawIconEx, GetCursorInfo, GetIconInfo, CURSORINFO, CURSOR_SHOWING, DI_NORMAL, HICON, ICONINFO};
            let mut ci = CURSORINFO { cbSize: std::mem::size_of::<CURSORINFO>() as u32, ..Default::default() };
            if GetCursorInfo(&mut ci).is_ok() && ci.flags == CURSOR_SHOWING {
                let icon = HICON(ci.hCursor.0);
                let mut ii = ICONINFO::default();
                let (hx, hy) = if GetIconInfo(icon, &mut ii).is_ok() {
                    let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
                    let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0));
                    (ii.xHotspot as i32, ii.yHotspot as i32)
                } else {
                    (0, 0)
                };
                let _ = DrawIconEx(mem, ci.ptScreenPos.x - r.x - hx, ci.ptScreenPos.y - r.y - hy, icon, 0, 0, 0, None, DI_NORMAL);
            }
        }
        SelectObject(mem, old);
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: r.w,
                biHeight: -r.h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        GetDIBits(mem, bmp, 0, r.h as u32, Some(img.bgra.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
    }
    for px in img.bgra.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
    img
}
