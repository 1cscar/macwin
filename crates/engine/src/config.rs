//! Configuration model, persisted as TOML at `%APPDATA%\MacWin\config.toml`.

use crate::keys::{m, Chord, VK_BACK, VK_DOWN, VK_END, VK_F4, VK_HOME, VK_LEFT, VK_RIGHT, VK_UP};
use macwin_ime::ImeConfig;
use macwin_osd::OsdConfig;
use macwin_recorder::RecordingConfig;
use macwin_screenshot::{CaptureMode, ScreenshotConfig};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The commented default config shipped with the app (also the repo's `config.toml`).
pub const DEFAULT_TOML: &str = include_str!("../../../config.toml");

/// Which physical key plays a Mac modifier role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModKey {
    /// Left/Right Alt (PC keyboard: the key next to Space → Command).
    Alt,
    /// Left/Right Windows key (PC keyboard → Option).
    Win,
    /// Role disabled.
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shortcut {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EngineConfig {
    /// Global enabled state (toggled by the hotkey).
    pub enabled: bool,
    /// Global toggle hotkey in physical keys, e.g. "ctrl+alt+m".
    pub toggle_hotkey: String,
    /// Physical key used as Command.
    pub cmd_key: ModKey,
    /// Physical key used as Option.
    pub option_key: ModKey,
    /// Caps Lock: tap = switch Chinese/English, hold = Caps Lock.
    pub caps_lock_switch: bool,
    /// Caps Lock tap/hold threshold in milliseconds.
    pub tap_threshold_ms: u32,
    /// Cmd+<key> → Ctrl+<key> for every key in `cmd_ctrl_keys`.
    pub remap_cmd_to_ctrl: bool,
    pub cmd_ctrl_keys: Vec<String>,
    /// Cmd+Q → Alt+F4.
    pub remap_cmd_q_to_alt_f4: bool,
    /// Cmd+←/→/↑/↓, Option+←/→, Cmd/Option+Backspace.
    pub text_edit_keys: bool,
    /// Extra user mappings; these win over the built-ins.
    pub shortcuts: Vec<Shortcut>,
    /// Process names or window titles (`*` / `?` wildcards, case-insensitive)
    /// where the engine passes everything through untouched.
    pub exclusions: Vec<String>,
    /// Pause while a full-screen game / presentation is in front.
    pub auto_disable_fullscreen: bool,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            toggle_hotkey: "ctrl+alt+m".into(),
            cmd_key: ModKey::Alt,
            option_key: ModKey::Win,
            caps_lock_switch: true,
            tap_threshold_ms: 300,
            remap_cmd_to_ctrl: true,
            cmd_ctrl_keys: ["c", "v", "x", "z", "a", "s", "f", "w"].map(String::from).to_vec(),
            remap_cmd_q_to_alt_f4: true,
            text_edit_keys: true,
            shortcuts: Vec::new(),
            exclusions: [
                "mstsc.exe",
                "msrdc.exe",
                "vmconnect.exe",
                "vmware*.exe",
                "virtualbox*.exe",
                "parsecd.exe",
                "teamviewer*.exe",
            ]
            .map(String::from)
            .to_vec(),
            auto_disable_fullscreen: true,
        }
    }
}

/// App-level options (startup, privileges, updates).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    /// Start MacWin when you sign in to Windows.
    pub autostart: bool,
    /// Relaunch elevated so the hook also works in admin windows.
    pub run_as_admin: bool,
    /// Check GitHub Releases for updates at startup.
    pub check_updates: bool,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self { autostart: true, run_as_admin: false, check_updates: true }
    }
}

/// Whole settings file. Unknown sections (screenshot, recorder, …) are kept
/// verbatim in `extra` so saving from the UI never drops them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub general: GeneralConfig,
    pub engine: EngineConfig,
    pub ime: ImeConfig,
    pub osd: OsdConfig,
    pub screenshot: ScreenshotConfig,
    pub recorder: RecordingConfig,
    #[serde(flatten)]
    pub extra: toml::Table,
}

impl Config {
    pub fn default_path() -> PathBuf {
        let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| ".".into());
        base.join("MacWin").join("config.toml")
    }

    pub fn parse(s: &str) -> Result<Config, String> {
        toml::from_str(s).map_err(|e| e.to_string())
    }

    /// Load the config; writes the commented default file when it does not exist.
    /// On a parse error the defaults are returned with the error, and the file is left alone.
    pub fn load_or_create(path: &Path) -> (Config, Option<String>) {
        match std::fs::read_to_string(path) {
            Ok(s) => match Self::parse(&s) {
                Ok(c) => (c, None),
                Err(e) => (Config::default(), Some(format!("設定檔格式錯誤，暫用預設值：{e}"))),
            },
            Err(_) => {
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = std::fs::write(path, DEFAULT_TOML);
                (Self::parse(DEFAULT_TOML).unwrap_or_default(), None)
            }
        }
    }

    pub fn to_toml(&self) -> Result<String, String> {
        let body = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        Ok(format!(
            "# MacWin 設定檔（TOML）— 由設定介面儲存，可直接手動編輯。\n# 完整註解版見 https://github.com/ 專案內 config.toml\n\n{body}"
        ))
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(path, self.to_toml()?).map_err(|e| e.to_string())
    }
}

/// Engine settings pre-processed for the hook (no string work on the hot path).
#[derive(Debug, Clone)]
pub struct Compiled {
    pub cmd_key: ModKey,
    pub option_key: ModKey,
    pub caps_lock_switch: bool,
    pub tap_threshold_ms: u32,
    pub hotkey: Option<Chord>,
    /// (from mods incl. CMD/OPT/SHIFT/CTRL, vk) → output chord sequence.
    pub map: HashMap<Chord, Vec<Chord>>,
    /// Exact chords that trigger an engine action instead of keys.
    pub actions: HashMap<Chord, crate::machine::Action>,
}

impl Compiled {
    /// Build the lookup tables. Bad entries are skipped and reported.
    pub fn from_config(c: &EngineConfig) -> (Compiled, Vec<String>) {
        let mut warn = Vec::new();
        let mut map = HashMap::new();
        let mut put = |from: Chord, to: &[Chord]| {
            map.insert(from, to.to_vec());
        };
        if c.remap_cmd_to_ctrl {
            for k in &c.cmd_ctrl_keys {
                match crate::keys::vk_from_name(k) {
                    Some(vk) => put(Chord::new(m::CMD, vk), &[Chord::new(m::CTRL, vk)]),
                    None => warn.push(format!("cmd_ctrl_keys：未知按鍵 {k:?}")),
                }
            }
        }
        if c.remap_cmd_q_to_alt_f4 {
            put(Chord::new(m::CMD, 0x51), &[Chord::new(m::ALT, VK_F4)]);
        }
        if c.text_edit_keys {
            put(Chord::new(m::CMD, VK_LEFT), &[Chord::new(0, VK_HOME)]);
            put(Chord::new(m::CMD, VK_RIGHT), &[Chord::new(0, VK_END)]);
            put(Chord::new(m::CMD, VK_UP), &[Chord::new(m::CTRL, VK_HOME)]);
            put(Chord::new(m::CMD, VK_DOWN), &[Chord::new(m::CTRL, VK_END)]);
            put(Chord::new(m::OPT, VK_LEFT), &[Chord::new(m::CTRL, VK_LEFT)]);
            put(Chord::new(m::OPT, VK_RIGHT), &[Chord::new(m::CTRL, VK_RIGHT)]);
            put(Chord::new(m::OPT, VK_BACK), &[Chord::new(m::CTRL, VK_BACK)]);
            // Cmd+Backspace: select to line start, then delete.
            put(Chord::new(m::CMD, VK_BACK), &[Chord::new(m::SHIFT, VK_HOME), Chord::new(0, VK_BACK)]);
        }
        for s in &c.shortcuts {
            // `to` may be a comma-separated sequence: "shift+home, backspace".
            let to: Result<Vec<Chord>, String> = s.to.split(',').map(Chord::parse).collect();
            match (Chord::parse(&s.from), to) {
                (Ok(f), Ok(t)) => {
                    if f.mods & (m::CMD | m::OPT) == 0 {
                        warn.push(format!("shortcuts：{:?} 需包含 cmd 或 option", s.from));
                    } else if t.iter().any(|c| c.mods & (m::CMD | m::OPT) != 0) {
                        warn.push(format!("shortcuts：輸出 {:?} 不能含 cmd/option", s.to));
                    } else {
                        put(f, &t);
                    }
                }
                (Err(e), _) | (_, Err(e)) => warn.push(format!("shortcuts：{e}")),
            }
        }
        let hotkey = match Chord::parse(&c.toggle_hotkey) {
            Ok(h) => Some(h),
            Err(e) => {
                warn.push(format!("toggle_hotkey：{e}"));
                None
            }
        };
        (
            Compiled {
                cmd_key: c.cmd_key,
                option_key: c.option_key,
                caps_lock_switch: c.caps_lock_switch,
                tap_threshold_ms: c.tap_threshold_ms.clamp(80, 2000),
                hotkey,
                map,
                actions: HashMap::new(),
            },
            warn,
        )
    }
}

impl Compiled {
    /// Cmd+Shift+3/4 (and +Ctrl for clipboard-only), like macOS.
    pub fn with_capture_hotkeys(mut self, on: bool) -> Self {
        use crate::machine::Action::Capture;
        self.actions.clear();
        if on {
            for (vk, mode) in [(0x33, CaptureMode::Fullscreen), (0x34, CaptureMode::Region)] {
                self.actions.insert(Chord::new(m::CMD | m::SHIFT, vk), Capture(mode, false));
                self.actions.insert(Chord::new(m::CMD | m::SHIFT | m::CTRL, vk), Capture(mode, true));
            }
            self.actions.insert(Chord::new(m::CMD | m::SHIFT, 0x35), crate::machine::Action::CaptureBar);
        }
        self
    }
}

/// Compile the hook tables for a whole config.
pub fn compile(c: &Config) -> (Compiled, Vec<String>) {
    let (comp, warn) = Compiled::from_config(&c.engine);
    (comp.with_capture_hotkeys(c.screenshot.hotkeys), warn)
}

/// Case-insensitive glob match supporting `*` and `?`.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

pub fn is_excluded(patterns: &[String], exe: &str, title: &str) -> bool {
    patterns.iter().any(|p| glob_match(p, exe) || (!title.is_empty() && glob_match(p, title)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_default_matches_code_default() {
        let c = Config::parse(DEFAULT_TOML).expect("config.toml parses");
        assert_eq!(c.general, GeneralConfig::default());
        assert_eq!(c.engine, EngineConfig::default());
        assert_eq!(c.ime, ImeConfig::default());
        assert_eq!(c.osd, OsdConfig::default());
        assert_eq!(c.screenshot, ScreenshotConfig::default());
        assert_eq!(c.recorder, RecordingConfig::default());
    }

    #[test]
    fn roundtrip_keeps_unknown_sections() {
        let c = Config::parse(DEFAULT_TOML).unwrap();
        let again = Config::parse(&c.to_toml().unwrap()).unwrap();
        assert_eq!(c, again);
    }

    #[test]
    fn globbing() {
        assert!(glob_match("vmware*.exe", "VMware-vmx.exe"));
        assert!(glob_match("mstsc.exe", "MSTSC.EXE"));
        assert!(!glob_match("mstsc.exe", "mstsc.exe.bak"));
        assert!(glob_match("*遠端*", "我的遠端桌面"));
        assert!(glob_match("a?c", "abc"));
    }

    #[test]
    fn compile_reports_bad_entries() {
        let mut c = EngineConfig::default();
        c.shortcuts.push(Shortcut { from: "cmd+k".into(), to: "ctrl+k".into() });
        c.shortcuts.push(Shortcut { from: "ctrl+k".into(), to: "ctrl+j".into() });
        c.shortcuts.push(Shortcut { from: "cmd+nope".into(), to: "ctrl+j".into() });
        let (comp, warn) = Compiled::from_config(&c);
        assert_eq!(warn.len(), 2);
        assert_eq!(comp.map[&Chord::new(m::CMD, 0x4B)], vec![Chord::new(m::CTRL, 0x4B)]);
    }
}
