//! MacWin screenshot — Windows.Graphics.Capture, Mac-style flow.
//!
//! * Cmd+Shift+3 — whole desktop
//! * Cmd+Shift+4 — drag a region; Space toggles window picking
//! * add Ctrl   — clipboard only (no file, no thumbnail), like macOS
//!
//! After a capture: copy to clipboard (optional), show a bottom-right
//! thumbnail; ignoring it saves the PNG, clicking it hands off to the annotator.

pub mod capture;
mod gdi;
pub mod image;
pub mod native;
pub mod overlay;
pub mod thumb;

use image::Image;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMode {
    Fullscreen,
    Region,
    Window,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenshotConfig {
    /// Cmd+Shift+3 / 4 hotkeys.
    pub hotkeys: bool,
    /// Use Windows' own screenshot tools (Snipping Tool overlay, Win+PrintScreen)
    /// instead of MacWin's built-in capture.
    pub native: bool,
    /// "Desktop" or an absolute folder path.
    pub save_dir: String,
    /// Also copy every capture to the clipboard.
    pub copy_clipboard: bool,
    /// Show the bottom-right thumbnail (click to annotate).
    pub thumbnail: bool,
    pub thumbnail_seconds: u32,
}

impl Default for ScreenshotConfig {
    fn default() -> Self {
        Self {
            hotkeys: true,
            native: true,
            save_dir: "Desktop".into(),
            copy_clipboard: true,
            thumbnail: true,
            thumbnail_seconds: 5,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Outcome {
    Saved(PathBuf),
    Copied,
    /// The user clicked the thumbnail: the PNG is at `temp`, save to `target` when done.
    Annotate { temp: PathBuf, target: PathBuf },
    Cancelled,
    Failed(String),
}

static SELECTING: AtomicBool = AtomicBool::new(false);

/// Run one capture on the current thread (blocks through selection and thumbnail).
pub fn run(mode: CaptureMode, clipboard_only: bool, cfg: &ScreenshotConfig) -> Outcome {
    if SELECTING.swap(true, Ordering::AcqRel) {
        return Outcome::Cancelled; // a selection overlay is already up
    }
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    capture::init_thread();
    thumb::close_current();
    let img = grab(mode);
    SELECTING.store(false, Ordering::Release);
    let Some(img) = img else { return Outcome::Cancelled };
    finish(img, clipboard_only, cfg)
}

/// Let the user pick a region (Space = window) on a frozen desktop, e.g. for recording.
pub fn select_region() -> Option<image::Rect> {
    if SELECTING.swap(true, Ordering::AcqRel) {
        return None;
    }
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    capture::init_thread();
    thumb::close_current();
    let desk = capture::desktop();
    let r = match overlay::select(&desk, false) {
        overlay::Selection::Region(r) | overlay::Selection::Window(_, r) => Some(r),
        overlay::Selection::Cancel => None,
    };
    SELECTING.store(false, Ordering::Release);
    r
}

fn grab(mode: CaptureMode) -> Option<Image> {
    let desk = capture::desktop();
    match mode {
        CaptureMode::Fullscreen => Some(desk.image),
        CaptureMode::Region | CaptureMode::Window => {
            match overlay::select(&desk, mode == CaptureMode::Window) {
                overlay::Selection::Region(r) => {
                    desk.image.crop(image::Rect { x: r.x - desk.bounds.x, y: r.y - desk.bounds.y, ..r })
                }
                overlay::Selection::Window(hwnd, r) => {
                    // WGC gets the real window content even if it is covered.
                    capture::window(hwnd).ok().or_else(|| {
                        desk.image.crop(image::Rect { x: r.x - desk.bounds.x, y: r.y - desk.bounds.y, ..r })
                    })
                }
                overlay::Selection::Cancel => None,
            }
        }
    }
}

fn finish(img: Image, clipboard_only: bool, cfg: &ScreenshotConfig) -> Outcome {
    let png = match img.to_png() {
        Ok(p) => p,
        Err(e) => return Outcome::Failed(e),
    };
    if clipboard_only {
        return match img.to_clipboard(Some(&png)) {
            Ok(()) => Outcome::Copied,
            Err(e) => Outcome::Failed(e),
        };
    }
    if cfg.copy_clipboard {
        let _ = img.to_clipboard(Some(&png));
    }
    let target = next_path(&save_dir(cfg));
    if cfg.thumbnail && thumb::show(&img, cfg.thumbnail_seconds) == thumb::ThumbResult::Annotate {
        let temp = std::env::temp_dir().join("MacWin").join(target.file_name().unwrap_or_default());
        return match image::write_file(&temp, &png) {
            Ok(()) => Outcome::Annotate { temp, target },
            Err(e) => Outcome::Failed(e),
        };
    }
    match image::write_file(&target, &png) {
        Ok(()) => Outcome::Saved(target),
        Err(e) => Outcome::Failed(e),
    }
}

/// Save edited PNG bytes from the annotator (and copy them if configured).
pub fn save_png(bytes: &[u8], target: &Path, copy: bool) -> Result<(), String> {
    image::write_file(target, bytes)?;
    if copy {
        Image::from_png(bytes)?.to_clipboard(Some(bytes))?;
    }
    Ok(())
}

/// Copy PNG bytes to the clipboard.
pub fn copy_png(bytes: &[u8]) -> Result<(), String> {
    Image::from_png(bytes)?.to_clipboard(Some(bytes))
}

pub fn save_dir(cfg: &ScreenshotConfig) -> PathBuf {
    let d = cfg.save_dir.trim();
    if d.is_empty() || d.eq_ignore_ascii_case("desktop") {
        desktop_dir()
    } else {
        PathBuf::from(d)
    }
}

fn desktop_dir() -> PathBuf {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        if let Ok(p) = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None) {
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            if !s.is_empty() {
                return PathBuf::from(s);
            }
        }
    }
    std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Desktop")).unwrap_or_else(|| ".".into())
}

/// `截圖 2026-12-19 15.04.05.png`, with ` (2)` etc. when taken.
pub(crate) fn next_path(dir: &Path) -> PathBuf {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let base = format!(
        "截圖 {:04}-{:02}-{:02} {:02}.{:02}.{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    );
    let mut p = dir.join(format!("{base}.png"));
    let mut n = 2;
    while p.exists() {
        p = dir.join(format!("{base} ({n}).png"));
        n += 1;
    }
    p
}
