//! Opens Windows' snipping overlay like Cmd+Shift+4, then toggles window mode like Space.
use macwin_screenshot::native;
use std::time::{Duration, Instant};

fn main() {
    let t = Instant::now();
    println!("open: {} in {:?}", native::open(false), t.elapsed());
    std::thread::sleep(Duration::from_millis(500));
    let t = Instant::now();
    native::toggle_window_mode();
    println!("toggle → window in {:?}, active={}", t.elapsed(), native::active());
    std::thread::sleep(Duration::from_millis(1500));
}
