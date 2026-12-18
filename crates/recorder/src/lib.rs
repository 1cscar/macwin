//! MacWin recorder — Media Foundation hardware encoder MP4.
//!
//! M0 scaffold: config model. M4 implements MF hardware encoders (H.264/HEVC/AV1),
//! mic/system-audio capture, click overlay, tray stop button.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EncoderPreset {
    H264,
    Hevc,
    Av1,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordingConfig {
    pub mic: bool,
    pub system_audio: bool,
    /// Render mouse clicks into the recording.
    pub show_clicks: bool,
    pub preset: EncoderPreset,
}

impl Default for RecordingConfig {
    fn default() -> Self {
        Self { mic: false, system_audio: true, show_clicks: false, preset: EncoderPreset::H264 }
    }
}

pub struct Recorder {
    pub config: RecordingConfig,
    pub recording: bool,
}

impl Recorder {
    pub fn new() -> Self {
        Self { config: RecordingConfig::default(), recording: false }
    }

    pub fn start(&mut self) -> Option<()> {
        self.recording = true;
        Some(())
    }

    pub fn stop(&mut self) {
        self.recording = false;
    }
}
impl Default for Recorder {
    fn default() -> Self {
        Self::new()
    }
}
