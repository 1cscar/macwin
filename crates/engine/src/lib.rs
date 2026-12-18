//! MacWin engine — LL keyboard hook (LLKWHOOK_S) + SendInput mapping.
//!
//! M0 scaffold: config model, key constants, minimal SendInput helper.
//! Full hook/remap logic lands in M1 (kanata-style layers, tap/hold mods).

use serde::{Deserialize, Serialize};
use std::path::Path;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SendInput, INPUT, INPUT_TYPE, KEYBD_EVENT_FLAGS,
};

/// Virtual key codes used by the engine (windows-rs newtypes flattened to u32).
pub mod keys {
    pub const VK_CONTROL: u32 = 0x11;
    pub const VK_MENU: u32 = 0x0A; // Alt / Option
    pub const VK_M: u32 = 0x4D;
    pub const VK_CAPITAL: u32 = 0x14;
}

/// Engine configuration (persisted to TOML).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineConfig {
    /// Global enabled state (toggled by Ctrl+Alt+M).
    pub enabled: bool,
    /// Global toggle hotkey, e.g. "ctrl+alt+m".
    pub toggle_hotkey: String,
    /// Caps Lock tap/hold threshold in milliseconds.
    pub tap_threshold_ms: u32,
    /// Cmd+C/V/X/Z/A/S/F/W -> Ctrl equivalents.
    pub remap_cmd_to_ctrl: bool,
    /// Cmd+Q -> Alt+F4.
    pub remap_cmd_q_to_alt_f4: bool,
    /// Cmd+arrows / Option+arrows / Cmd+Backspace text-edit keys.
    pub text_edit_keys: bool,
    /// Exclusion list: process names or window titles (globs allowed).
    pub exclusions: Vec<String>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            toggle_hotkey: "ctrl+alt+m".into(),
            tap_threshold_ms: 250,
            remap_cmd_to_ctrl: true,
            remap_cmd_q_to_alt_f4: true,
            text_edit_keys: true,
            exclusions: vec![
                "Parsec.*".into(),
                "Sun jam.*".into(),
                "Vmware.*".into(),
                "VirtualBox.*".into(),
                "TeamViewer.*".into(),
            ],
        }
    }
}

impl EngineConfig {
    /// Load from a TOML file (returns default when missing).
    pub fn load(path: impl AsRef<Path>) -> Self {
        std::fs::read_to_string(path.as_ref())
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default()
    }

    /// Serialize to TOML string.
    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_else(|_| String::new())
    }
}

/// The engine: owns config + hook state.
pub struct Engine {
    pub config: EngineConfig,
    pub installed: bool,
}

impl Engine {
    pub fn new() -> Self {
        Self { config: EngineConfig::default(), installed: false }
    }

    /// Install the LL keyboard hook (stub — M1 wires LLKWHOOK_S).
    pub fn install(&mut self) -> Option<()> {
        self.installed = true;
        Some(())
    }

    /// Remove the hook (stub).
    pub fn uninstall(&mut self) {
        self.installed = false;
    }

    /// Toggle global enabled/disabled (Ctrl+Alt+M).
    pub fn toggle(&mut self) -> bool {
        self.config.enabled = !self.config.enabled;
        self.config.enabled
    }
}

/// Inject a single key press (down+up) via SendInput.
pub fn send_key(vk: u16) -> u32 {
    unsafe {
        let mut input = INPUT::default();
        input.r#type = INPUT_TYPE(1); // INPUT_KEYBOARD
        input.Anonymous.ki.wVk = windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(vk);
        input.Anonymous.ki.dwFlags = KEYBD_EVENT_FLAGS(0);
        let arr = [input; 1];
        SendInput(&arr, std::mem::size_of::<INPUT>() as i32)
    }
}

/// Query whether a virtual key is currently down.
pub fn is_key_down(vk: u16) -> bool {
    unsafe { GetKeyState(vk as i32) & 0x80i16 != 0 }
}