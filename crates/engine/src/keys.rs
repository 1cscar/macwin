//! Virtual-key constants, key-name parsing and chord ("cmd+shift+left") parsing.

pub const VK_BACK: u16 = 0x08;
pub const VK_TAB: u16 = 0x09;
pub const VK_RETURN: u16 = 0x0D;
pub const VK_SHIFT: u16 = 0x10;
pub const VK_CONTROL: u16 = 0x11;
pub const VK_MENU: u16 = 0x12;
pub const VK_CAPITAL: u16 = 0x14;
pub const VK_ESCAPE: u16 = 0x1B;
pub const VK_SPACE: u16 = 0x20;
pub const VK_PRIOR: u16 = 0x21;
pub const VK_NEXT: u16 = 0x22;
pub const VK_END: u16 = 0x23;
pub const VK_HOME: u16 = 0x24;
pub const VK_LEFT: u16 = 0x25;
pub const VK_UP: u16 = 0x26;
pub const VK_RIGHT: u16 = 0x27;
pub const VK_DOWN: u16 = 0x28;
pub const VK_INSERT: u16 = 0x2D;
pub const VK_DELETE: u16 = 0x2E;
pub const VK_LWIN: u16 = 0x5B;
pub const VK_RWIN: u16 = 0x5C;
pub const VK_APPS: u16 = 0x5D;
pub const VK_F1: u16 = 0x70;
pub const VK_F4: u16 = 0x73;
pub const VK_NUMLOCK: u16 = 0x90;
pub const VK_LSHIFT: u16 = 0xA0;
pub const VK_RSHIFT: u16 = 0xA1;
pub const VK_LCONTROL: u16 = 0xA2;
pub const VK_RCONTROL: u16 = 0xA3;
pub const VK_LMENU: u16 = 0xA4;
pub const VK_RMENU: u16 = 0xA5;
/// Unassigned VK used to "mask" a lone Alt/Win release so Windows does not
/// open the menu bar or the Start menu (same trick AutoHotkey uses).
pub const VK_PACKET: u16 = 0xE7; // text typed by a program (KEYEVENTF_UNICODE)
pub const VK_MASK: u16 = 0xE8;

/// Modifier bit set. CMD/OPT are the Mac roles, the rest are Windows modifiers.
pub mod m {
    pub const CMD: u8 = 1;
    pub const OPT: u8 = 2;
    pub const CTRL: u8 = 4;
    pub const SHIFT: u8 = 8;
    pub const ALT: u8 = 16;
    pub const WIN: u8 = 32;
}

/// Keys that need KEYEVENTF_EXTENDEDKEY when injected.
pub fn is_extended(vk: u16) -> bool {
    matches!(
        vk,
        VK_PRIOR | VK_NEXT | VK_END | VK_HOME | VK_LEFT | VK_UP | VK_RIGHT | VK_DOWN
            | VK_INSERT | VK_DELETE | VK_LWIN | VK_RWIN | VK_APPS | VK_RCONTROL
            | VK_RMENU | VK_NUMLOCK
    )
}

pub fn is_ctrl(vk: u16) -> bool {
    matches!(vk, VK_CONTROL | VK_LCONTROL | VK_RCONTROL)
}
pub fn is_shift(vk: u16) -> bool {
    matches!(vk, VK_SHIFT | VK_LSHIFT | VK_RSHIFT)
}
pub fn is_alt(vk: u16) -> bool {
    matches!(vk, VK_MENU | VK_LMENU | VK_RMENU)
}
pub fn is_win(vk: u16) -> bool {
    matches!(vk, VK_LWIN | VK_RWIN)
}
pub fn is_modifier(vk: u16) -> bool {
    is_ctrl(vk) || is_shift(vk) || is_alt(vk) || is_win(vk)
}

/// Parse a single key name (case-insensitive) into a virtual-key code.
pub fn vk_from_name(name: &str) -> Option<u16> {
    let n = name.trim().to_ascii_lowercase();
    if n.len() == 1 {
        let c = n.as_bytes()[0];
        if c.is_ascii_lowercase() {
            return Some((c - b'a' + 0x41) as u16);
        }
        if c.is_ascii_digit() {
            return Some((c - b'0' + 0x30) as u16);
        }
    }
    if let Some(num) = n.strip_prefix('f') {
        if let Ok(i) = num.parse::<u16>() {
            if (1..=24).contains(&i) {
                return Some(VK_F1 + i - 1);
            }
        }
    }
    Some(match n.as_str() {
        "left" | "←" => VK_LEFT,
        "right" | "→" => VK_RIGHT,
        "up" | "↑" => VK_UP,
        "down" | "↓" => VK_DOWN,
        "home" => VK_HOME,
        "end" => VK_END,
        "pageup" | "pgup" => VK_PRIOR,
        "pagedown" | "pgdn" => VK_NEXT,
        "backspace" | "back" => VK_BACK,
        "delete" | "del" => VK_DELETE,
        "insert" | "ins" => VK_INSERT,
        "tab" => VK_TAB,
        "enter" | "return" => VK_RETURN,
        "esc" | "escape" => VK_ESCAPE,
        "space" => VK_SPACE,
        "capslock" | "caps" => VK_CAPITAL,
        "minus" | "-" => 0xBD,
        "equal" | "plus" | "=" => 0xBB,
        "comma" | "," => 0xBC,
        "period" | "." => 0xBE,
        "slash" | "/" => 0xBF,
        "semicolon" | ";" => 0xBA,
        "quote" | "'" => 0xDE,
        "backquote" | "grave" | "`" => 0xC0,
        "lbracket" | "[" => 0xDB,
        "rbracket" | "]" => 0xDD,
        "backslash" | "\\" => 0xDC,
        _ => return None,
    })
}

/// A key plus modifiers, e.g. `cmd+shift+left`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Chord {
    pub mods: u8,
    pub vk: u16,
}

impl Chord {
    pub const fn new(mods: u8, vk: u16) -> Self {
        Self { mods, vk }
    }

    /// Parse `"cmd+shift+z"`. Modifier aliases: cmd/command/⌘, opt/option/⌥,
    /// ctrl/control, shift, alt, win/meta.
    pub fn parse(s: &str) -> Result<Chord, String> {
        let parts: Vec<&str> = s.split('+').map(str::trim).filter(|p| !p.is_empty()).collect();
        let (key, mods) = parts.split_last().ok_or_else(|| format!("空白快捷鍵：{s:?}"))?;
        let mut bits = 0u8;
        for md in mods {
            bits |= match md.to_ascii_lowercase().as_str() {
                "cmd" | "command" | "⌘" => m::CMD,
                "opt" | "option" | "⌥" => m::OPT,
                "ctrl" | "control" | "^" => m::CTRL,
                "shift" | "⇧" => m::SHIFT,
                "alt" => m::ALT,
                "win" | "meta" | "super" => m::WIN,
                other => return Err(format!("未知修飾鍵 {other:?}（於 {s:?}）")),
            };
        }
        let vk = vk_from_name(key).ok_or_else(|| format!("未知按鍵 {key:?}（於 {s:?}）"))?;
        Ok(Chord { mods: bits, vk })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_chords() {
        assert_eq!(Chord::parse("cmd+c").unwrap(), Chord::new(m::CMD, 0x43));
        assert_eq!(Chord::parse("Ctrl+Alt+M").unwrap(), Chord::new(m::CTRL | m::ALT, 0x4D));
        assert_eq!(Chord::parse("shift+home").unwrap(), Chord::new(m::SHIFT, VK_HOME));
        assert_eq!(Chord::parse("alt+f4").unwrap(), Chord::new(m::ALT, VK_F4));
        assert!(Chord::parse("hyper+x").is_err());
        assert!(Chord::parse("").is_err());
    }
}
