//! Pure keyboard state machine: physical key event in → pass/suppress,
//! keys to inject and side actions out. No Win32 here, so it is unit-tested.
//!
//! Model (PC keyboard defaults): physical Alt = Command, physical Win = Option.
//! A role key is *deferred*: its press is swallowed until we know what it is for.
//! * role + mapped key  → inject the mapped chord(s), the role never reaches Windows.
//! * role + other key   → "flush": replay the role key down, then the key (Alt+Tab keeps working).
//! * role tapped alone  → Option(Win) replays a Win tap (Start menu), Command(Alt) is swallowed.

use crate::config::{Compiled, ModKey};
use crate::keys::*;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Out {
    Down(u16),
    Up(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    ToggleEnabled,
    ToggleIme,
    /// Screenshot; `true` = clipboard only.
    Capture(macwin_screenshot::CaptureMode, bool),
    /// Cmd+Shift+5: screenshot / recording toolbar (or stop recording).
    CaptureBar,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Decision {
    /// Let the original event through.
    pub pass: bool,
    pub inject: Vec<Out>,
    pub action: Option<Action>,
}

impl Decision {
    fn pass() -> Self {
        Self { pass: true, ..Default::default() }
    }
    fn block() -> Self {
        Self::default()
    }
    fn inject(inject: Vec<Out>) -> Self {
        Self { pass: false, inject, action: None }
    }
    fn action(a: Action) -> Self {
        Self { pass: false, inject: vec![], action: Some(a) }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Ctx {
    /// Event timestamp in ms (KBDLLHOOKSTRUCT.time).
    pub time: u32,
    /// Engine enabled and foreground app not excluded.
    pub active: bool,
    /// Caps Lock toggle is currently on.
    pub caps_on: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Idle,
    /// Pressed, swallowed, Windows has not seen it.
    Held { vk: u16, used: bool },
    /// Replayed to Windows; it is down there too.
    Flushed { vk: u16 },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    Cmd,
    Opt,
}

pub struct Machine {
    cfg: Arc<Compiled>,
    phys: [bool; 256],
    swallow_up: [bool; 256],
    cmd: Role,
    opt: Role,
    /// Caps Lock pressed at (time, long-press already fired).
    caps: Option<(u32, bool)>,
}

fn key_matches(k: ModKey, vk: u16) -> bool {
    match k {
        ModKey::Alt => is_alt(vk),
        ModKey::Win => is_win(vk),
        ModKey::None => false,
    }
}

impl Machine {
    pub fn new(cfg: Arc<Compiled>) -> Self {
        Self {
            cfg,
            phys: [false; 256],
            swallow_up: [false; 256],
            cmd: Role::Idle,
            opt: Role::Idle,
            caps: None,
        }
    }

    pub fn set_config(&mut self, cfg: Arc<Compiled>) {
        self.cfg = cfg;
    }

    fn role_of(&self, vk: u16) -> Option<Which> {
        if key_matches(self.cfg.cmd_key, vk) {
            Some(Which::Cmd)
        } else if key_matches(self.cfg.option_key, vk) {
            Some(Which::Opt)
        } else {
            None
        }
    }

    fn role_mut(&mut self, w: Which) -> &mut Role {
        match w {
            Which::Cmd => &mut self.cmd,
            Which::Opt => &mut self.opt,
        }
    }

    fn down(&self, vks: &[u16]) -> bool {
        vks.iter().any(|&v| self.phys[v as usize])
    }

    /// Physical modifier state as plain Windows modifiers (for the hotkey).
    fn phys_mods(&self) -> u8 {
        let mut b = 0;
        if self.down(&[VK_LCONTROL, VK_RCONTROL, VK_CONTROL]) {
            b |= m::CTRL;
        }
        if self.down(&[VK_LSHIFT, VK_RSHIFT, VK_SHIFT]) {
            b |= m::SHIFT;
        }
        if self.down(&[VK_LMENU, VK_RMENU, VK_MENU]) {
            b |= m::ALT;
        }
        if self.down(&[VK_LWIN, VK_RWIN]) {
            b |= m::WIN;
        }
        b
    }

    /// Modifiers that Windows currently sees down because they were passed through
    /// (excludes deferred/flushed role keys).
    fn passthrough_mods(&self) -> u8 {
        let mut b = self.phys_mods();
        let roles = [self.cfg.cmd_key, self.cfg.option_key];
        if roles.contains(&ModKey::Alt) {
            b &= !m::ALT;
        }
        if roles.contains(&ModKey::Win) {
            b &= !m::WIN;
        }
        b
    }

    /// Physically held vks of the given modifier class (for exact release/restore).
    fn held_vks(&self, bit: u8) -> Vec<u16> {
        let set: &[u16] = match bit {
            m::CTRL => &[VK_LCONTROL, VK_RCONTROL],
            m::SHIFT => &[VK_LSHIFT, VK_RSHIFT],
            m::ALT => &[VK_LMENU, VK_RMENU],
            m::WIN => &[VK_LWIN, VK_RWIN],
            _ => &[],
        };
        set.iter().copied().filter(|&v| self.phys[v as usize]).collect()
    }

    pub fn on_key(&mut self, vk: u16, is_down: bool, ctx: Ctx) -> Decision {
        let vk = vk & 0xFF;
        let i = vk as usize;
        if is_down {
            let repeat = self.phys[i];
            self.phys[i] = true;
            self.on_down(vk, repeat, ctx)
        } else {
            self.phys[i] = false;
            self.on_up(vk, ctx)
        }
    }

    fn on_down(&mut self, vk: u16, repeat: bool, ctx: Ctx) -> Decision {
        // 1. Global toggle hotkey works even while disabled.
        if let Some(hk) = self.cfg.hotkey {
            if vk == hk.vk && !repeat && self.phys_mods() == hk.mods {
                self.swallow_up[vk as usize] = true;
                for w in [Which::Cmd, Which::Opt] {
                    if let Role::Held { vk, .. } = *self.role_mut(w) {
                        *self.role_mut(w) = Role::Held { vk, used: true };
                    }
                }
                return Decision::action(Action::ToggleEnabled);
            }
        }
        if self.swallow_up[vk as usize] && repeat {
            return Decision::block();
        }
        if !ctx.active {
            return Decision::pass();
        }

        // 2. Role keys (Command / Option).
        if let Some(w) = self.role_of(vk) {
            return match *self.role_mut(w) {
                Role::Idle => {
                    *self.role_mut(w) = Role::Held { vk, used: false };
                    Decision::block()
                }
                Role::Held { vk: held, .. } => {
                    if held != vk {
                        // The other side's key of the same role: ignore it entirely.
                        self.swallow_up[vk as usize] = true;
                    }
                    Decision::block()
                }
                Role::Flushed { .. } => Decision::pass(),
            };
        }

        // 3. Caps Lock tap / hold.
        if vk == VK_CAPITAL && self.cfg.caps_lock_switch {
            match self.caps {
                None => {
                    self.caps = Some((ctx.time, false));
                    return Decision::block();
                }
                Some((t0, fired)) => {
                    if !fired && ctx.time.wrapping_sub(t0) >= self.cfg.tap_threshold_ms {
                        self.caps = Some((t0, true));
                        return Decision::inject(caps_tap());
                    }
                    return Decision::block();
                }
            }
        }

        // 4. Plain modifiers pass through untouched.
        if is_modifier(vk) {
            return Decision::pass();
        }

        // 5. Regular key: is a role active?
        let cmd_on = self.cmd != Role::Idle;
        let opt_on = self.opt != Role::Idle;
        if !cmd_on && !opt_on {
            return Decision::pass();
        }
        let phys = self.passthrough_mods() & (m::CTRL | m::SHIFT | m::ALT | m::WIN);
        let roles = if cmd_on { m::CMD } else { 0 } | if opt_on { m::OPT } else { 0 };
        let exact = Chord::new(roles | phys, vk);
        if let Some(&a) = self.cfg.actions.get(&exact) {
            self.mark_used();
            self.swallow_up[vk as usize] = true;
            return Decision::action(a);
        }
        let found = self.cfg.map.get(&exact).map(|s| (s.clone(), exact)).or_else(|| {
            // Fall back to ignoring Shift, which then stays held: Cmd+Shift+← = Shift+Home.
            if phys & m::SHIFT != 0 {
                let loose = Chord::new(roles | (phys & !m::SHIFT), vk);
                self.cfg.map.get(&loose).map(|s| (s.clone(), loose))
            } else {
                None
            }
        });

        match found {
            Some((seq, from)) => {
                for w in [Which::Cmd, Which::Opt] {
                    if let Role::Held { vk, .. } = *self.role_mut(w) {
                        *self.role_mut(w) = Role::Held { vk, used: true };
                    }
                }
                self.swallow_up[vk as usize] = true;
                Decision::inject(self.emit(&seq, from.mods))
            }
            None => {
                // Not ours: replay deferred role keys first so Windows sees e.g. Alt+Tab.
                let mut out = Vec::new();
                for w in [Which::Cmd, Which::Opt] {
                    if let Role::Held { vk: rvk, .. } = *self.role_mut(w) {
                        out.push(Out::Down(rvk));
                        *self.role_mut(w) = Role::Flushed { vk: rvk };
                    }
                }
                if out.is_empty() {
                    return Decision::pass();
                }
                out.push(Out::Down(vk));
                Decision::inject(out)
            }
        }
    }

    fn mark_used(&mut self) {
        for w in [Which::Cmd, Which::Opt] {
            if let Role::Held { vk, .. } = *self.role_mut(w) {
                *self.role_mut(w) = Role::Held { vk, used: true };
            }
        }
    }

    /// Build the injection for a mapped chord sequence.
    fn emit(&self, seq: &[Chord], from_mods: u8) -> Vec<Out> {
        let mut out = Vec::new();
        // Flushed role keys are down in Windows: lift them for the duration.
        let flushed: Vec<u16> = [self.cmd, self.opt]
            .iter()
            .filter_map(|r| if let Role::Flushed { vk } = r { Some(*vk) } else { None })
            .collect();
        for &f in &flushed {
            out.push(Out::Up(f));
        }
        let have = self.passthrough_mods();
        for chord in seq {
            // Physical modifiers that were part of the trigger but not wanted in the output.
            let lift = have & from_mods & !chord.mods & (m::CTRL | m::SHIFT);
            let lifted: Vec<u16> = [m::CTRL, m::SHIFT]
                .iter()
                .filter(|b| lift & **b != 0)
                .flat_map(|b| self.held_vks(*b))
                .collect();
            for &v in &lifted {
                out.push(Out::Up(v));
            }
            let mut pressed = Vec::new();
            for (bit, mvk) in [(m::CTRL, VK_LCONTROL), (m::SHIFT, VK_LSHIFT), (m::ALT, VK_LMENU), (m::WIN, VK_LWIN)] {
                let already = have & bit != 0 && lift & bit == 0;
                if chord.mods & bit != 0 && !already {
                    out.push(Out::Down(mvk));
                    pressed.push(mvk);
                }
            }
            out.push(Out::Down(chord.vk));
            out.push(Out::Up(chord.vk));
            for &p in pressed.iter().rev() {
                out.push(Out::Up(p));
            }
            for &v in &lifted {
                out.push(Out::Down(v));
            }
        }
        for &f in &flushed {
            out.push(Out::Down(f));
            out.push(Out::Down(VK_MASK));
            out.push(Out::Up(VK_MASK));
        }
        out
    }

    fn on_up(&mut self, vk: u16, ctx: Ctx) -> Decision {
        if self.swallow_up[vk as usize] {
            self.swallow_up[vk as usize] = false;
            return Decision::block();
        }

        if let Some(w) = self.role_of(vk) {
            match *self.role_mut(w) {
                Role::Held { vk: held, used } if held == vk => {
                    *self.role_mut(w) = Role::Idle;
                    if !used && is_win(vk) {
                        // Lone Option(Win) tap keeps opening Start.
                        return Decision::inject(vec![Out::Down(vk), Out::Up(vk)]);
                    }
                    return Decision::block();
                }
                Role::Flushed { vk: held } if held == vk => {
                    *self.role_mut(w) = Role::Idle;
                    return Decision::pass();
                }
                _ => return Decision::pass(),
            }
        }

        if vk == VK_CAPITAL {
            if let Some((t0, fired)) = self.caps.take() {
                if fired {
                    return Decision::block();
                }
                if ctx.time.wrapping_sub(t0) >= self.cfg.tap_threshold_ms || ctx.caps_on {
                    // Long press, or a tap while Caps Lock is on (turns it off, like macOS).
                    return Decision::inject(caps_tap());
                }
                return Decision::action(Action::ToggleIme);
            }
        }
        Decision::pass()
    }
}

fn caps_tap() -> Vec<Out> {
    vec![Out::Down(VK_CAPITAL), Out::Up(VK_CAPITAL)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::EngineConfig;
    use Out::*;

    fn machine() -> Machine {
        Machine::new(Arc::new(Compiled::from_config(&EngineConfig::default()).0))
    }
    fn ctx(time: u32) -> Ctx {
        Ctx { time, active: true, caps_on: false }
    }
    const C: u16 = 0x43;
    const M: u16 = 0x4D;
    const Q: u16 = 0x51;
    const E: u16 = 0x45;

    #[test]
    fn plain_typing_passes() {
        let mut mc = machine();
        assert!(mc.on_key(C, true, ctx(0)).pass);
        assert!(mc.on_key(C, false, ctx(1)).pass);
    }

    #[test]
    fn cmd_c_becomes_ctrl_c() {
        let mut mc = machine();
        assert_eq!(mc.on_key(VK_LMENU, true, ctx(0)), Decision::block());
        let d = mc.on_key(C, true, ctx(10));
        assert!(!d.pass);
        assert_eq!(d.inject, vec![Down(VK_LCONTROL), Down(C), Up(C), Up(VK_LCONTROL)]);
        assert_eq!(mc.on_key(C, false, ctx(20)), Decision::block());
        // Alt was never seen by Windows, so its release is swallowed too.
        assert_eq!(mc.on_key(VK_LMENU, false, ctx(30)), Decision::block());
    }

    #[test]
    fn cmd_q_is_alt_f4() {
        let mut mc = machine();
        mc.on_key(VK_RMENU, true, ctx(0));
        let d = mc.on_key(Q, true, ctx(1));
        assert_eq!(d.inject, vec![Down(VK_LMENU), Down(VK_F4), Up(VK_F4), Up(VK_LMENU)]);
    }

    #[test]
    fn cmd_tab_flushes_alt() {
        let mut mc = machine();
        mc.on_key(VK_LMENU, true, ctx(0));
        let d = mc.on_key(VK_TAB, true, ctx(1));
        assert_eq!(d.inject, vec![Down(VK_LMENU), Down(VK_TAB)]);
        assert!(mc.on_key(VK_TAB, false, ctx(2)).pass);
        assert!(mc.on_key(VK_TAB, true, ctx(3)).pass);
        assert!(mc.on_key(VK_TAB, false, ctx(4)).pass);
        assert!(mc.on_key(VK_LMENU, false, ctx(5)).pass);
    }

    #[test]
    fn mapped_key_after_flush_lifts_and_masks_alt() {
        let mut mc = machine();
        mc.on_key(VK_LMENU, true, ctx(0));
        mc.on_key(VK_TAB, true, ctx(1));
        mc.on_key(VK_TAB, false, ctx(2));
        let d = mc.on_key(C, true, ctx(3));
        assert_eq!(
            d.inject,
            vec![
                Up(VK_LMENU),
                Down(VK_LCONTROL),
                Down(C),
                Up(C),
                Up(VK_LCONTROL),
                Down(VK_LMENU),
                Down(VK_MASK),
                Up(VK_MASK)
            ]
        );
    }

    #[test]
    fn shift_stays_for_selection() {
        let mut mc = machine();
        assert!(mc.on_key(VK_LSHIFT, true, ctx(0)).pass);
        mc.on_key(VK_LMENU, true, ctx(1));
        let d = mc.on_key(VK_LEFT, true, ctx(2));
        assert_eq!(d.inject, vec![Down(VK_HOME), Up(VK_HOME)]);
    }

    #[test]
    fn cmd_backspace_deletes_to_line_start() {
        let mut mc = machine();
        mc.on_key(VK_LMENU, true, ctx(0));
        let d = mc.on_key(VK_BACK, true, ctx(1));
        assert_eq!(
            d.inject,
            vec![Down(VK_LSHIFT), Down(VK_HOME), Up(VK_HOME), Up(VK_LSHIFT), Down(VK_BACK), Up(VK_BACK)]
        );
    }

    #[test]
    fn option_arrow_moves_by_word_and_lone_win_opens_start() {
        let mut mc = machine();
        mc.on_key(VK_LWIN, true, ctx(0));
        let d = mc.on_key(VK_RIGHT, true, ctx(1));
        assert_eq!(d.inject, vec![Down(VK_LCONTROL), Down(VK_RIGHT), Up(VK_RIGHT), Up(VK_LCONTROL)]);
        mc.on_key(VK_RIGHT, false, ctx(2));
        assert_eq!(mc.on_key(VK_LWIN, false, ctx(3)), Decision::block());

        mc.on_key(VK_LWIN, true, ctx(10));
        let d = mc.on_key(VK_LWIN, false, ctx(20));
        assert_eq!(d.inject, vec![Down(VK_LWIN), Up(VK_LWIN)]);
    }

    #[test]
    fn win_e_still_works() {
        let mut mc = machine();
        mc.on_key(VK_LWIN, true, ctx(0));
        let d = mc.on_key(E, true, ctx(1));
        assert_eq!(d.inject, vec![Down(VK_LWIN), Down(E)]);
        assert!(mc.on_key(VK_LWIN, false, ctx(2)).pass);
    }

    #[test]
    fn caps_tap_toggles_ime_hold_toggles_caps() {
        let mut mc = machine();
        assert_eq!(mc.on_key(VK_CAPITAL, true, ctx(0)), Decision::block());
        assert_eq!(mc.on_key(VK_CAPITAL, false, ctx(100)).action, Some(Action::ToggleIme));

        mc.on_key(VK_CAPITAL, true, ctx(1000));
        let d = mc.on_key(VK_CAPITAL, false, ctx(1500));
        assert_eq!(d.inject, caps_tap());
        assert_eq!(d.action, None);

        // Auto-repeat past the threshold fires once, release does nothing more.
        mc.on_key(VK_CAPITAL, true, ctx(2000));
        assert_eq!(mc.on_key(VK_CAPITAL, true, ctx(2100)), Decision::block());
        assert_eq!(mc.on_key(VK_CAPITAL, true, ctx(2400)).inject, caps_tap());
        assert_eq!(mc.on_key(VK_CAPITAL, true, ctx(2450)), Decision::block());
        assert_eq!(mc.on_key(VK_CAPITAL, false, ctx(2500)), Decision::block());
    }

    #[test]
    fn caps_tap_while_caps_on_turns_it_off() {
        let mut mc = machine();
        let on = Ctx { caps_on: true, ..ctx(0) };
        mc.on_key(VK_CAPITAL, true, on);
        assert_eq!(mc.on_key(VK_CAPITAL, false, on).inject, caps_tap());
    }

    #[test]
    fn hotkey_toggles_even_when_inactive() {
        let mut mc = machine();
        let off = Ctx { active: false, ..ctx(0) };
        assert!(mc.on_key(VK_LCONTROL, true, off).pass);
        assert!(mc.on_key(VK_LMENU, true, off).pass);
        assert_eq!(mc.on_key(M, true, off).action, Some(Action::ToggleEnabled));
        assert_eq!(mc.on_key(M, false, off), Decision::block());
        assert!(mc.on_key(VK_LMENU, false, off).pass);
    }

    #[test]
    fn hotkey_while_active_swallows_cmd() {
        let mut mc = machine();
        mc.on_key(VK_LCONTROL, true, ctx(0));
        mc.on_key(VK_LMENU, true, ctx(1));
        assert_eq!(mc.on_key(M, true, ctx(2)).action, Some(Action::ToggleEnabled));
        assert_eq!(mc.on_key(VK_LMENU, false, ctx(3)), Decision::block());
    }

    #[test]
    fn inactive_passes_everything() {
        let mut mc = machine();
        let off = Ctx { active: false, ..ctx(0) };
        assert!(mc.on_key(VK_LMENU, true, off).pass);
        assert!(mc.on_key(C, true, off).pass);
        assert!(mc.on_key(VK_CAPITAL, true, off).pass);
        assert!(mc.on_key(VK_CAPITAL, false, off).pass);
    }

    #[test]
    fn cmd_shift_4_triggers_region_capture() {
        use macwin_screenshot::CaptureMode;
        let mut mc = Machine::new(Arc::new(Compiled::from_config(&EngineConfig::default()).0.with_capture_hotkeys(true)));
        assert!(mc.on_key(VK_LSHIFT, true, ctx(0)).pass);
        mc.on_key(VK_LMENU, true, ctx(1));
        let d = mc.on_key(0x34, true, ctx(2));
        assert_eq!(d.action, Some(Action::Capture(CaptureMode::Region, false)));
        assert!(d.inject.is_empty() && !d.pass);
        assert_eq!(mc.on_key(0x34, false, ctx(3)), Decision::block());
        assert_eq!(mc.on_key(VK_LMENU, false, ctx(4)), Decision::block());
        // Ctrl variant = clipboard only.
        mc.on_key(VK_LCONTROL, true, ctx(5));
        mc.on_key(VK_LMENU, true, ctx(6));
        assert_eq!(mc.on_key(0x33, true, ctx(7)).action, Some(Action::Capture(CaptureMode::Fullscreen, true)));
    }

    #[test]
    fn apple_layout_swaps_roles() {
        let c = EngineConfig { cmd_key: ModKey::Win, option_key: ModKey::Alt, ..Default::default() };
        let mut mc = Machine::new(Arc::new(Compiled::from_config(&c).0));
        mc.on_key(VK_LWIN, true, ctx(0));
        assert_eq!(mc.on_key(C, true, ctx(1)).inject, vec![Down(VK_LCONTROL), Down(C), Up(C), Up(VK_LCONTROL)]);
    }
}
