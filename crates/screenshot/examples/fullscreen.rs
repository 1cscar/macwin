//! Cmd+Shift+3 path: Win+PrintScreen, then move the file to `dir` (default: a temp folder).
use macwin_screenshot::native;
fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| std::env::temp_dir().join("macwin-shot").display().to_string()));
    let t = std::time::Instant::now();
    let mark = native::Mark::now();
    native::fullscreen();
    println!("saved: {:?} in {:?}", native::collect(&mark, false, Some(&dir)), t.elapsed());
}
