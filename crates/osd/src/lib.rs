//! MacWin OSD — center-screen 「中/A」 overlay + tray menu.
//!
//! M0 scaffold: message model. M1 wires the layered-window overlay and tray.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OsdMessage {
    /// Current IME language switched to Chinese.
    Chinese,
    /// Current IME language switched to English (Latin).
    LatinA,
    /// Mapping engine enabled (Ctrl+Alt+M).
    Enabled,
    /// Mapping engine disabled.
    Disabled,
    /// Recording started/stopped.
    Recording,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsdConfig {
    /// How long the overlay stays visible (ms).
    pub duration_ms: u32,
    /// Center-screen placement (Mac style) vs bottom-right.
    pub center: bool,
}

impl Default for OsdConfig {
    fn default() -> Self {
        Self { duration_ms: 900, center: true }
    }
}

pub struct OsdOverlay {
    pub config: OsdConfig,
}

impl OsdOverlay {
    pub fn new() -> Self {
        Self { config: OsdConfig::default() }
    }

    /// Show a message (stub — M1 wires the overlay window).
    pub fn show(&mut self, _msg: OsdMessage) {}
}