//! Smoke test: capture the desktop with WGC and write it as PNG.
//! `cargo run -p macwin-screenshot --example grab -- out.png`
use macwin_screenshot::capture;

fn main() {
    unsafe {
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    capture::init_thread();
    let out = std::env::args().nth(1).unwrap_or_else(|| "grab.png".into());
    for (h, r) in capture::monitors() {
        let t = std::time::Instant::now();
        match capture::monitor(h) {
            Ok(img) => println!("WGC monitor {:?}: {}x{} in {:?}", r, img.width, img.height, t.elapsed()),
            Err(e) => println!("WGC monitor {:?} failed: {e}", r),
        }
    }
    unsafe {
        let fg = windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow();
        match capture::window(fg) {
            Ok(img) => println!("WGC foreground window: {}x{}", img.width, img.height),
            Err(e) => println!("WGC window failed: {e}"),
        }
        println!("WGC supported: {:?}", windows::Graphics::Capture::GraphicsCaptureSession::IsSupported());
    }
    let t = std::time::Instant::now();
    let d = capture::desktop();
    println!("desktop {:?} in {:?}", d.bounds, t.elapsed());
    std::fs::write(&out, d.image.to_png().unwrap()).unwrap();
    println!("wrote {out}");
}
