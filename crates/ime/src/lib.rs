//! MacWin IME bridge — Chinese/English toggle for the focused window.
//!
//! * `imm`  : IMM32 via the window's default IME window (`WM_IME_CONTROL`),
//!   works for Microsoft Bopomofo / Pinyin / Changjie (TSF IMEs expose it too).
//! * `shift`/`ctrl_space`: inject the IME's own toggle key, for third-party IMEs.
//! * `auto` : IMM first; Shift only when the IME answers but ignores IMM. (A slow
//!   window still gets the IMM message, so a Shift on top would switch it back.)

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::Ime::ImmGetDefaultIMEWnd;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, GetKeyboardLayoutList, SendInput, HKL, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
    MapVirtualKeyW, MAPVK_VK_TO_VSC, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW, SendMessageTimeoutW,
    GUITHREADINFO, SMTO_ABORTIFHUNG, WM_INPUTLANGCHANGEREQUEST,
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

/// What became of an IMM switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Switched {
    Yes,
    /// The window is slow to answer: the request is queued and will be applied.
    Pending,
    /// The IME answers but stays as it was: it does not support IMM.
    Ignored,
}

/// Switch through IMM and give the IME a moment to report the new state.
fn switch_language(hwnd: HWND, lang: ImeLanguage) -> Switched {
    let mut slow = false;
    for wait in [0, 5, 15, 30, 50] {
        std::thread::sleep(Duration::from_millis(wait));
        if write_language(hwnd, lang) {
            return Switched::Yes;
        }
        slow |= read_language(hwnd).is_none();
        if slow {
            return Switched::Pending;
        }
    }
    Switched::Ignored
}

fn layout_of(hwnd: HWND) -> HKL {
    unsafe { GetKeyboardLayout(GetWindowThreadProcessId(hwnd, None)) }
}

fn is_chinese(l: HKL) -> bool {
    const LANG_CHINESE: usize = 0x04;
    l.0 as usize & 0x3FF == LANG_CHINESE
}

/// Traditional Chinese (Taiwan) input methods, whose Ctrl keys type punctuation.
fn is_bopomofo_family(l: HKL) -> bool {
    l.0 as usize & 0xFFFF == 0x0404
}

/// A window on a plain English keyboard has no Chinese mode to switch on:
/// give it the Chinese input method first.
fn to_chinese_layout(hwnd: HWND) -> bool {
    let mut list = [HKL::default(); 32];
    let n = unsafe { GetKeyboardLayoutList(Some(&mut list)) }.max(0) as usize;
    let Some(&zh) = list[..n.min(list.len())].iter().find(|l| is_chinese(**l)) else { return false };
    unsafe {
        let _ = PostMessageW(hwnd, WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(zh.0 as isize));
    }
    for _ in 0..40 {
        if is_chinese(layout_of(hwnd)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

fn key(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16,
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

/// A key press that may stand for Chinese punctuation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PunctKey {
    pub vk: u16,
    /// The physical Shift key that is down.
    pub shift: Option<u16>,
    pub option: bool,
}

/// How to get a punctuation mark out of Microsoft Bopomofo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Punct {
    /// Ctrl+key: becomes part of the text being composed.
    Ctrl(u16),
    CtrlShift(u16),
    /// No key for it: typed as text (ends the composition).
    Char(char),
}

/// Punctuation of the Mac's Zhuyin keyboard.
pub fn mac_punctuation(vk: u16, shift: bool, option: bool) -> Option<Punct> {
    use Punct::*;
    Some(match (vk, shift, option) {
        (0xBC, true, false) => Ctrl(0xBC),      // ，
        (0xBE, true, false) => Ctrl(0xBE),      // 。
        (0xBF, true, false) => CtrlShift(0xBF), // ？
        (0xBA, true, false) => CtrlShift(0xBA), // ：
        (0x31, true, false) => CtrlShift(0x31), // ！
        (0xDC, _, false) => Ctrl(0xDE),         // 、
        (0xDE, false, false) => Ctrl(0xDE),     // 、
        (0xDE, true, false) => Ctrl(0xBA),      // ；
        (0xDB, false, false) => Char('「'),
        (0xDD, false, false) => Char('」'),
        (0xDB, true, false) => Char('『'),
        (0xDD, true, false) => Char('』'),
        (0x39, true, false) => Char('（'),
        (0x30, true, false) => Char('）'),
        (0xBC, true, true) => Char('《'),
        (0xBE, true, true) => Char('》'),
        _ => return None,
    })
}

fn text(c: char) -> Vec<INPUT> {
    let mut out = Vec::new();
    for unit in c.encode_utf16(&mut [0; 2]) {
        for flags in [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP] {
            let mut i = key(0, false);
            i.Anonymous.ki = KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: *unit, dwFlags: flags, time: 0, dwExtraInfo: INJECT_TAG };
            out.push(i);
        }
    }
    out
}

/// Type `k` as Chinese punctuation in Chinese mode, else as what it normally is
/// (`symbol` for an Option combination). Held Shift goes back down afterwards.
pub fn type_punctuation(k: PunctKey, symbol: Option<char>) {
    const CTRL: u16 = 0xA2;
    const MASK: u16 = 0xE8; // keeps the IME from taking the lifted Shift as a tap
    let tap = |v: u16| [key(v, false), key(v, true)];
    let hwnd = focus_window();
    let chinese = is_bopomofo_family(layout_of(hwnd)) && read_language(hwnd) == Some(ImeLanguage::Chinese);
    let mark = mac_punctuation(k.vk, k.shift.is_some(), k.option).filter(|_| chinese);
    let mut seq: Vec<INPUT> = Vec::new();
    match (mark, symbol) {
        (Some(Punct::Char(c)), _) | (None, Some(c)) => {
            seq.extend(tap(MASK));
            seq.extend(text(c));
        }
        (None, None) => seq.extend(tap(k.vk)),
        (Some(Punct::Ctrl(v)), _) => {
            if let Some(s) = k.shift {
                seq.extend(tap(MASK));
                seq.push(key(s, true));
            }
            seq.push(key(CTRL, false));
            seq.extend(tap(v));
            seq.push(key(CTRL, true));
            if let Some(s) = k.shift {
                seq.push(key(s, false));
                seq.extend(tap(MASK));
            }
        }
        (Some(Punct::CtrlShift(v)), _) => {
            seq.push(key(CTRL, false));
            seq.extend(tap(v));
            seq.push(key(CTRL, true));
        }
    }
    unsafe {
        SendInput(&seq, std::mem::size_of::<INPUT>() as i32);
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
        let mut result = None;
        if !is_chinese(layout_of(hwnd)) && to_chinese_layout(hwnd) {
            // It was typing English, whatever the new input method starts in.
            switch_language(hwnd, ImeLanguage::Chinese);
            result = Some(ImeLanguage::Chinese);
        }
        let current = read_language(hwnd);
        if result.is_none() && matches!(method, ToggleMethod::Auto | ToggleMethod::Imm) {
            if let Some(cur) = current {
                if switch_language(hwnd, cur.flip()) != Switched::Ignored {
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
