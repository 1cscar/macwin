//! MacWin IME bridge — Chinese/English toggle for the focused window.
//!
//! * `imm`  : IMM32 via the window's default IME window (`WM_IME_CONTROL`),
//!   works for Microsoft Bopomofo / Pinyin / Changjie (TSF IMEs expose it too).
//! * `shift`/`ctrl_space`: inject the IME's own toggle key, for third-party IMEs.
//! * `auto` : IMM first, verify it took effect, otherwise fall back to Shift.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::Ime::ImmGetDefaultIMEWnd;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
    VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, SendMessageTimeoutW,
    GUITHREADINFO, SMTO_ABORTIFHUNG,
};

/// `dwExtraInfo` tag on everything MacWin injects ("MACW").
pub const INJECT_TAG: usize = 0x4D41_4357;

const WM_IME_CONTROL: u32 = 0x0283;
const IMC_GETCONVERSIONMODE: usize = 0x0001;
const IMC_SETCONVERSIONMODE: usize = 0x0002;
const IMC_GETOPENSTATUS: usize = 0x0005;
const IMC_SETOPENSTATUS: usize = 0x0006;
const IME_CMODE_NATIVE: isize = 0x0001;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImeLanguage {
    Chinese,
    English,
}

impl ImeLanguage {
    pub fn flip(self) -> Self {
        match self {
            Self::Chinese => Self::English,
            Self::English => Self::Chinese,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToggleMethod {
    Auto,
    Imm,
    Shift,
    CtrlSpace,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImeConfig {
    /// Remember Chinese/English state per application.
    pub per_app_state: bool,
    pub toggle_method: ToggleMethod,
}

impl Default for ImeConfig {
    fn default() -> Self {
        Self { per_app_state: false, toggle_method: ToggleMethod::Auto }
    }
}

/// The window that has keyboard focus (falls back to the foreground window).
pub fn focus_window() -> HWND {
    unsafe {
        let fg = GetForegroundWindow();
        let tid = GetWindowThreadProcessId(fg, None);
        let mut gi = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        if GetGUIThreadInfo(tid, &mut gi).is_ok() && !gi.hwndFocus.0.is_null() {
            gi.hwndFocus
        } else {
            fg
        }
    }
}

fn ime_control(hwnd: HWND, cmd: usize, value: isize) -> Option<isize> {
    unsafe {
        let ime = ImmGetDefaultIMEWnd(hwnd);
        if ime.0.is_null() {
            return None;
        }
        let mut result = 0usize;
        let ok = SendMessageTimeoutW(
            ime,
            WM_IME_CONTROL,
            WPARAM(cmd),
            LPARAM(value),
            SMTO_ABORTIFHUNG,
            150,
            Some(&mut result),
        );
        (ok.0 != 0).then_some(result as isize)
    }
}

/// Current language of `hwnd`'s IME, if it can be read through IMM.
pub fn read_language(hwnd: HWND) -> Option<ImeLanguage> {
    let open = ime_control(hwnd, IMC_GETOPENSTATUS, 0)?;
    if open == 0 {
        return Some(ImeLanguage::English);
    }
    let mode = ime_control(hwnd, IMC_GETCONVERSIONMODE, 0)?;
    Some(if mode & IME_CMODE_NATIVE != 0 { ImeLanguage::Chinese } else { ImeLanguage::English })
}

/// Set `hwnd`'s IME language through IMM. Returns whether it reads back as requested.
pub fn write_language(hwnd: HWND, lang: ImeLanguage) -> bool {
    let Some(open) = ime_control(hwnd, IMC_GETOPENSTATUS, 0) else { return false };
    if lang == ImeLanguage::Chinese && open == 0 {
        ime_control(hwnd, IMC_SETOPENSTATUS, 1);
    }
    let Some(mode) = ime_control(hwnd, IMC_GETCONVERSIONMODE, 0) else { return false };
    let new = match lang {
        ImeLanguage::Chinese => mode | IME_CMODE_NATIVE,
        ImeLanguage::English => mode & !IME_CMODE_NATIVE,
    };
    if new != mode {
        ime_control(hwnd, IMC_SETCONVERSIONMODE, new);
    }
    read_language(hwnd) == Some(lang)
}

fn key(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                time: 0,
                dwExtraInfo: INJECT_TAG,
            },
        },
    }
}

fn tap(vks: &[u16]) {
    let mut v: Vec<INPUT> = vks.iter().map(|&k| key(k, false)).collect();
    v.extend(vks.iter().rev().map(|&k| key(k, true)));
    unsafe {
        SendInput(&v, std::mem::size_of::<INPUT>() as i32);
    }
}

pub struct ImeBridge {
    pub config: ImeConfig,
    per_app: HashMap<String, ImeLanguage>,
    /// Best guess when the IME cannot be read (key-toggle methods).
    last: ImeLanguage,
}

impl Default for ImeBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl ImeBridge {
    pub fn new() -> Self {
        Self { config: ImeConfig::default(), per_app: HashMap::new(), last: ImeLanguage::English }
    }

    /// Toggle the focused window's language. Returns the new language (best effort)
    /// and records it for `app` when per-app state is on.
    pub fn toggle(&mut self, app: &str) -> ImeLanguage {
        let hwnd = focus_window();
        let method = self.config.toggle_method;
        let current = read_language(hwnd);
        let mut result = None;
        if matches!(method, ToggleMethod::Auto | ToggleMethod::Imm) {
            if let Some(cur) = current {
                if write_language(hwnd, cur.flip()) {
                    result = Some(cur.flip());
                }
            }
        }
        if result.is_none() && method != ToggleMethod::Imm {
            match method {
                ToggleMethod::CtrlSpace => tap(&[0xA2, 0x20]),
                _ => tap(&[0xA0]),
            }
            std::thread::sleep(Duration::from_millis(60));
            result = read_language(hwnd).filter(|l| Some(*l) != current).or(Some(
                current.unwrap_or(self.last).flip(),
            ));
        }
        let lang = result.unwrap_or_else(|| current.unwrap_or(self.last));
        self.last = lang;
        if self.config.per_app_state {
            self.per_app.insert(app.to_ascii_lowercase(), lang);
        }
        lang
    }

    /// When `app` comes to the foreground: re-apply its remembered language.
    /// Returns the language applied, if any.
    pub fn restore(&mut self, app: &str) -> Option<ImeLanguage> {
        if !self.config.per_app_state {
            return None;
        }
        let want = *self.per_app.get(&app.to_ascii_lowercase())?;
        let hwnd = focus_window();
        if read_language(hwnd) == Some(want) || write_language(hwnd, want) {
            self.last = want;
            Some(want)
        } else {
            None
        }
    }

    pub fn current(&self) -> ImeLanguage {
        read_language(focus_window()).unwrap_or(self.last)
    }
}
