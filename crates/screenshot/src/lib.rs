//! MacWin screenshot — Windows.Graphics.Capture (windows-rs).
//!
//! M0 scaffold: request/result model. M3 implements WGC region/window capture,
//! thumbnail overlay, annotate, clipboard.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CaptureTarget {
    /// Cmd+Shift+3 — whole desktop.
    Fullscreen,
    /// Cmd+Shift+4 — region select.
    Region { x: i32, y: i32, w: i32, h: i32 },
    /// 4 + Space — single window.
    Window { hwnd: isize },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptureRequest {
    pub target: CaptureTarget,
    /// Save folder ("Desktop" or explicit path).
    pub save_dir: String,
    /// Copy to clipboard as well.
    pub clipboard: bool,
    /// Show bottom-right thumbnail (click to annotate).
    pub thumbnail: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptureResult {
    pub path: Option<String>,
    pub width: u32,
    pub height: u32,
}

pub struct ScreenshotEngine {
    pub request: CaptureRequest,
}

impl ScreenshotEngine {
    pub fn new() -> Self {
        Self {
            request: CaptureRequest {
                target: CaptureTarget::Fullscreen,
                save_dir: "Desktop".into(),
                clipboard: true,
                thumbnail: true,
            },
        }
    }

    /// Capture (stub — M3 wires WGC).
    pub fn capture(&mut self) -> CaptureResult {
        CaptureResult { path: None, width: 0, height: 0 }
    }
}
impl Default for ScreenshotEngine {
    fn default() -> Self {
        Self::new()
    }
}
