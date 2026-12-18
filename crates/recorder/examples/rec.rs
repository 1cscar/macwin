//! Record the screen under the mouse for N seconds:
//! `cargo run -p macwin-recorder --example rec -- out.mp4 3`
use macwin_recorder::{Recording, RecordingConfig, Target};

fn main() {
    unsafe {
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let mut args = std::env::args().skip(1);
    let out = args.next().unwrap_or_else(|| "rec.mp4".into());
    let secs: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(3);
    let cfg = RecordingConfig { system_audio: true, mic: false, ..Default::default() };
    match Recording::start(Target::Screen, &cfg, out.into()) {
        Ok(r) => {
            println!("recording {:?}", r.info);
            std::thread::sleep(std::time::Duration::from_secs(secs));
            println!("stopped: {:?}", r.stop());
        }
        Err(e) => println!("start failed: {e}"),
    }
}
