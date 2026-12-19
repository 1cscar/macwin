//! Configuration model, persisted as TOML at `%APPDATA%\MacWin\config.toml`.

use crate::keys::*;
use crate::machine::Action;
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
    /// Keys from a remote-control tool use the Mac layout (Win = ⌘, Alt = ⌥),
    /// whatever the local keyboard is set to.
    pub remote_mac: bool,
    /// Remote-control tools that type through SendInput. While one of them runs,
    /// keys injected by other programs count as a Mac's keyboard.
    pub remote_apps: Vec<String>,
    /// Chinese punctuation on the same keys as on a Mac (Shift+, = ， · \\ = 、 · [ = 「 …).
    pub mac_punctuation: bool,
    /// Caps Lock: tap = switch Chinese/English, hold = Caps Lock.
    pub caps_lock_switch: bool,
    /// Caps Lock tap/hold threshold in milliseconds.
    pub tap_threshold_ms: u32,
    /// Cmd+<key> → Ctrl+<key>.
    pub remap_cmd_to_ctrl: bool,
    /// Every letter, digit and punctuation key (macOS behaviour). When false,
    /// only the keys in `cmd_ctrl_keys`.
    pub cmd_ctrl_all: bool,
    pub cmd_ctrl_keys: Vec<String>,
    /// Cmd+Q → Alt+F4.
    pub remap_cmd_q_to_alt_f4: bool,
    /// Cmd+←/→/↑/↓, Option+←/→/↑/↓, Cmd/Option+Backspace/Delete.
    pub text_edit_keys: bool,
    /// macOS system shortcuts: Cmd+Space search, Cmd+H/M minimize, Cmd+Option+Esc,
    /// Cmd+Ctrl+Q lock, Cmd+Ctrl+F full screen, Ctrl+←/→ desktops…
    pub mac_system_keys: bool,
    /// Physical Ctrl text keys like macOS: Ctrl+A/E line start/end, Ctrl+F/B/N/P,
    /// Ctrl+D/H/K (not in terminals, which have their own).
    pub ctrl_text_keys: bool,
    /// Option+letter types the Mac special characters (å ∫ ç ∂ …).
    pub option_chars: bool,
    /// Cmd+click → Ctrl+click.
    pub cmd_click: bool,
    /// Terminals get terminal shortcuts (Cmd+C → Ctrl+Shift+C …).
    pub terminal_apps: Vec<String>,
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
            remote_mac: true,
            remote_apps: ["TailRemote.exe", "remoting_host.exe"].map(String::from).to_vec(),
            mac_punctuation: true,
            caps_lock_switch: true,
            tap_threshold_ms: 500,
            remap_cmd_to_ctrl: true,
            cmd_ctrl_all: true,
            cmd_ctrl_keys: ["c", "v", "x", "z", "a", "s", "f", "w"].map(String::from).to_vec(),
            remap_cmd_q_to_alt_f4: true,
            text_edit_keys: true,
            mac_system_keys: true,
            ctrl_text_keys: true,
            option_chars: true,
            cmd_click: true,
            terminal_apps: [
                "WindowsTerminal.exe",
                "cmd.exe",
                "powershell.exe",
                "pwsh.exe",
                "conhost.exe",
                "OpenConsole.exe",
                "wezterm-gui.exe",
                "alacritty.exe",
                "mintty.exe",
                "Tabby.exe",
                "Hyper.exe",
                "kitty.exe",
                "putty.exe",
            ]
            .map(String::from)
            .to_vec(),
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
                Ok(mut c) => {
                    // 300 ms was the default before `mac_punctuation` existed; a relaxed
                    // tap counted as a hold and switched straight back.
                    if c.engine.tap_threshold_ms == 300 && !s.contains("mac_punctuation") {
                        c.engine.tap_threshold_ms = EngineConfig::default().tap_threshold_ms;
                    }
                    (c, None)
                }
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
            "# MacWin 設定檔（TOML）— 由設定介面儲存，可直接手動編輯。\n# 完整註解版見 https://github.com/1cscar/macwin/blob/main/config.toml\n\n{body}"
        ))
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(path, self.to_toml()?).map_err(|e| e.to_string())
    }
}

/// Kind of foreground app, for per-app shortcut tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AppClass {
    Default,
    Terminal,
    /// File Explorer (Finder-style keys).
    Explorer,
}

impl AppClass {
    pub fn of(exe: &str, terminal_apps: &[String]) -> AppClass {
        if exe.eq_ignore_ascii_case("explorer.exe") {
            AppClass::Explorer
        } else if terminal_apps.iter().any(|p| glob_match(p, exe)) {
            AppClass::Terminal
        } else {
            AppClass::Default
        }
    }
}

/// US "ABC" layout Option layer: (vk, shift) → character.
const OPTION_LAYER: &[(u16, char, char)] = &[
    (0x41, 'å', 'Å'), (0x42, '∫', 'ı'), (0x43, 'ç', 'Ç'), (0x44, '∂', 'Î'), (0x45, '´', '´'),
    // G is left out: Windows' Xbox Game Bar catches Win+G even when a hook blocks it.
    (0x46, 'ƒ', 'Ï'), (0x48, '˙', 'Ó'), (0x49, 'ˆ', 'ˆ'), (0x4A, '∆', 'Ô'),
    (0x4B, '˚', '\u{F8FF}'), (0x4C, '¬', 'Ò'), (0x4D, 'µ', 'Â'), (0x4E, '˜', '˜'), (0x4F, 'ø', 'Ø'),
    (0x50, 'π', '∏'), (0x51, 'œ', 'Œ'), (0x52, '®', '‰'), (0x53, 'ß', 'Í'), (0x54, '†', 'ˇ'),
    (0x55, '¨', '¨'), (0x56, '√', '◊'), (0x57, '∑', '„'), (0x58, '≈', '˛'), (0x59, '¥', 'Á'),
    (0x5A, 'Ω', '¸'),
    (0x31, '¡', '⁄'), (0x32, '™', '€'), (0x33, '£', '‹'), (0x34, '¢', '›'), (0x35, '∞', 'ﬁ'),
    (0x36, '§', 'ﬂ'), (0x37, '¶', '‡'), (0x38, '•', '°'), (0x39, 'ª', '·'), (0x30, 'º', '‚'),
    (0xBD, '–', '—'), (0xBB, '≠', '±'), (0xDB, '“', '”'), (0xDD, '‘', '’'), (0xDC, '«', '»'),
    (0xBA, '…', 'Ú'), (0xDE, 'æ', 'Æ'), (0xBC, '≤', '¯'), (0xBE, '≥', '˘'), (0xBF, '÷', '¿'),
    (0xC0, '`', '`'),
];

/// The character Option (+Shift) types with this key.
pub fn option_symbol(vk: u16, shift: bool) -> Option<char> {
    OPTION_LAYER.iter().find(|l| l.0 == vk).map(|l| if shift { l.2 } else { l.1 })
}

/// Engine settings pre-processed for the hook (no string work on the hot path).
#[derive(Debug, Clone)]
pub struct Compiled {
    pub cmd_key: ModKey,
    pub option_key: ModKey,
    pub remote_mac: bool,
    pub mac_punctuation: bool,
    pub caps_lock_switch: bool,
    pub tap_threshold_ms: u32,
    pub hotkey: Option<Chord>,
    /// (from mods incl. CMD/OPT/SHIFT/CTRL, vk) → output chord sequence.
    pub map: HashMap<Chord, Vec<Chord>>,
    /// Per-app overrides of `map`.
    pub app_map: HashMap<(AppClass, Chord), Vec<Chord>>,
    /// Exact Cmd/Option chords that trigger an engine action instead of keys.
    pub actions: HashMap<Chord, Action>,
    /// Physical Ctrl: system keys (everywhere) and text keys (not in terminals).
    pub ctrl_sys: HashMap<Chord, Vec<Chord>>,
    pub ctrl_text: HashMap<Chord, Vec<Chord>>,
    pub ctrl_actions: HashMap<Chord, Action>,
    /// Option+key → character (UTF-16).
    pub opt_chars: HashMap<(u16, bool), u16>,
    pub cmd_click: bool,
}

fn k(mods: u8, vk: u16) -> Chord {
    Chord::new(mods, vk)
}

impl Compiled {
    /// Build the lookup tables. Bad entries are skipped and reported.
    pub fn from_config(c: &EngineConfig) -> (Compiled, Vec<String>) {
        let mut warn = Vec::new();
        let mut map: HashMap<Chord, Vec<Chord>> = HashMap::new();
        let mut app_map = HashMap::new();
        let mut actions = HashMap::new();
        let mut ctrl_sys = HashMap::new();
        let mut ctrl_text = HashMap::new();
        let mut ctrl_actions = HashMap::new();
        let (cmd, opt, ctrl, shift, alt, win) = (m::CMD, m::OPT, m::CTRL, m::SHIFT, m::ALT, m::WIN);

        if c.remap_cmd_to_ctrl {
            if c.cmd_ctrl_all {
                let keys = (0x41..=0x5A).chain(0x30..=0x39).chain([0xBA, 0xBB, 0xBC, 0xBD, 0xBF, 0xDC, 0xDE, VK_RETURN]);
                for vk in keys {
                    map.insert(k(cmd, vk), vec![k(ctrl, vk)]);
                }
                // macOS meanings that differ from "just Ctrl".
                map.insert(k(cmd | shift, 0x5A), vec![k(ctrl, 0x59)]); // ⌘⇧Z redo → Ctrl+Y
                map.insert(k(cmd, 0xBE), vec![k(0, VK_ESCAPE)]); // ⌘. cancel
                map.insert(k(cmd, 0xDB), vec![k(alt, VK_LEFT)]); // ⌘[ back
                map.insert(k(cmd, 0xDD), vec![k(alt, VK_RIGHT)]); // ⌘] forward
                map.insert(k(cmd | opt, 0x49), vec![k(ctrl | shift, 0x49)]); // ⌘⌥I dev tools
                map.insert(k(cmd | opt, 0x4A), vec![k(ctrl | shift, 0x4A)]); // ⌘⌥J console
                map.insert(k(cmd | opt, 0x56), vec![k(ctrl, 0x56)]); // ⌘⌥V
            } else {
                for name in &c.cmd_ctrl_keys {
                    match vk_from_name(name) {
                        Some(vk) => {
                            map.insert(k(cmd, vk), vec![k(ctrl, vk)]);
                        }
                        None => warn.push(format!("cmd_ctrl_keys：未知按鍵 {name:?}")),
                    }
                }
            }
        }
        if c.remap_cmd_q_to_alt_f4 {
            map.insert(k(cmd, 0x51), vec![k(alt, VK_F4)]);
        }
        if c.text_edit_keys {
            map.insert(k(cmd, VK_LEFT), vec![k(0, VK_HOME)]);
            map.insert(k(cmd, VK_RIGHT), vec![k(0, VK_END)]);
            map.insert(k(cmd, VK_UP), vec![k(ctrl, VK_HOME)]);
            map.insert(k(cmd, VK_DOWN), vec![k(ctrl, VK_END)]);
            map.insert(k(opt, VK_LEFT), vec![k(ctrl, VK_LEFT)]);
            map.insert(k(opt, VK_RIGHT), vec![k(ctrl, VK_RIGHT)]);
            map.insert(k(opt, VK_UP), vec![k(ctrl, VK_UP)]);
            map.insert(k(opt, VK_DOWN), vec![k(ctrl, VK_DOWN)]);
            map.insert(k(opt, VK_BACK), vec![k(ctrl, VK_BACK)]);
            map.insert(k(opt, VK_DELETE), vec![k(ctrl, VK_DELETE)]);
            // Cmd+Backspace / Cmd+Delete: delete to line start / end.
            map.insert(k(cmd, VK_BACK), vec![k(shift, VK_HOME), k(0, VK_BACK)]);
            map.insert(k(cmd, VK_DELETE), vec![k(shift, VK_END), k(0, VK_DELETE)]);
        }
        if c.mac_system_keys {
            map.insert(k(cmd, VK_SPACE), vec![k(win, 0x53)]); // Spotlight → Windows search
            map.insert(k(cmd | opt, VK_ESCAPE), vec![k(ctrl | shift, VK_ESCAPE)]); // Force Quit → Task Manager
            map.insert(k(cmd | ctrl, 0x46), vec![k(0, VK_F1 + 10)]); // ⌃⌘F full screen → F11
            map.insert(k(cmd | ctrl, VK_SPACE), vec![k(win, 0xBE)]); // emoji picker
            map.insert(k(cmd | opt, 0x44), vec![k(win, 0x44)]); // ⌥⌘D → show desktop
            actions.insert(k(cmd, 0x48), Action::Minimize); // ⌘H hide
            actions.insert(k(cmd, 0x4D), Action::Minimize); // ⌘M minimize
            actions.insert(k(cmd | ctrl, 0x51), Action::LockScreen); // ⌃⌘Q
            ctrl_sys.insert(k(ctrl, VK_LEFT), vec![k(ctrl | win, VK_LEFT)]); // Spaces
            ctrl_sys.insert(k(ctrl, VK_RIGHT), vec![k(ctrl | win, VK_RIGHT)]);
            ctrl_sys.insert(k(ctrl, VK_UP), vec![k(win, VK_TAB)]); // Mission Control
            ctrl_actions.insert(k(ctrl, VK_SPACE), Action::ToggleIme); // input source
        }
        if c.ctrl_text_keys {
            for (vk, out) in [
                (0x41, vec![k(0, VK_HOME)]),
                (0x45, vec![k(0, VK_END)]),
                (0x46, vec![k(0, VK_RIGHT)]),
                (0x42, vec![k(0, VK_LEFT)]),
                (0x4E, vec![k(0, VK_DOWN)]),
                (0x50, vec![k(0, VK_UP)]),
                (0x44, vec![k(0, VK_DELETE)]),
                (0x48, vec![k(0, VK_BACK)]),
                (0x4B, vec![k(shift, VK_END), k(0, VK_DELETE)]),
            ] {
                ctrl_text.insert(k(ctrl, vk), out);
            }
        }

        // Terminals: copy/paste & co. live on Ctrl+Shift.
        for vk in [0x43, 0x56, 0x54, 0x57, 0x4E, 0x46, 0x41] {
            app_map.insert((AppClass::Terminal, k(cmd, vk)), vec![k(ctrl | shift, vk)]);
        }
        app_map.insert((AppClass::Terminal, k(cmd, 0x4B)), vec![k(ctrl, 0x4C)]); // ⌘K clear
        app_map.insert((AppClass::Terminal, k(cmd, VK_BACK)), vec![k(ctrl, 0x55)]); // kill line
        // File Explorer like Finder.
        app_map.insert((AppClass::Explorer, k(cmd, VK_BACK)), vec![k(0, VK_DELETE)]);
        app_map.insert((AppClass::Explorer, k(cmd, VK_UP)), vec![k(alt, VK_UP)]);
        app_map.insert((AppClass::Explorer, k(cmd, VK_DOWN)), vec![k(0, VK_RETURN)]);
        app_map.insert((AppClass::Explorer, k(cmd, 0x49)), vec![k(alt, VK_RETURN)]); // Get Info

        let mut opt_chars = HashMap::new();
        if c.option_chars {
            for &(vk, lo, hi) in OPTION_LAYER {
                opt_chars.insert((vk, false), lo as u32 as u16);
                if hi as u32 <= 0xFFFF {
                    opt_chars.insert((vk, true), hi as u32 as u16);
                }
            }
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
                        // User mappings win everywhere.
                        for app in [AppClass::Terminal, AppClass::Explorer] {
                            app_map.remove(&(app, f));
                        }
                        actions.remove(&f);
                        map.insert(f, t);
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
                remote_mac: c.remote_mac,
                mac_punctuation: c.mac_punctuation,
                caps_lock_switch: c.caps_lock_switch,
                tap_threshold_ms: c.tap_threshold_ms.clamp(80, 2000),
                hotkey,
                map,
                app_map,
                actions,
                ctrl_sys,
                ctrl_text,
                ctrl_actions,
                opt_chars,
                cmd_click: c.cmd_click,
            },
            warn,
        )
    }

    /// Cmd+Shift+3/4 (and +Ctrl for clipboard-only), Cmd+Shift+5, like macOS.
    pub fn with_capture_hotkeys(mut self, on: bool) -> Self {
        if on {
            for (vk, mode) in [(0x33, CaptureMode::Fullscreen), (0x34, CaptureMode::Region)] {
                self.actions.insert(k(m::CMD | m::SHIFT, vk), Action::Capture(mode, false));
                self.actions.insert(k(m::CMD | m::SHIFT | m::CTRL, vk), Action::Capture(mode, true));
            }
            self.actions.insert(k(m::CMD | m::SHIFT, 0x35), Action::CaptureBar);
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
    fn old_hold_threshold_is_upgraded_once() {
        let dir = std::env::temp_dir().join(format!("macwin-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, "[engine]\ntap_threshold_ms = 300\n").unwrap();
        let (mut c, _) = Config::load_or_create(&path);
        assert_eq!(c.engine.tap_threshold_ms, 500);
        // Chosen in the new version: kept.
        c.engine.tap_threshold_ms = 300;
        c.save(&path).unwrap();
        assert_eq!(Config::load_or_create(&path).0.engine.tap_threshold_ms, 300);
        std::fs::remove_dir_all(&dir).unwrap();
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
        assert_eq!(AppClass::of("WindowsTerminal.exe", &c.terminal_apps), AppClass::Terminal);
        assert_eq!(AppClass::of("Explorer.EXE", &c.terminal_apps), AppClass::Explorer);
        assert_eq!(AppClass::of("chrome.exe", &c.terminal_apps), AppClass::Default);
    }
}
