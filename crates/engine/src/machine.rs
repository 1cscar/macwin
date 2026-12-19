//! Pure keyboard state machine: physical key event in → pass/suppress,
//! keys to inject and side actions out. No Win32 here, so it is unit-tested.
//!
//! Model (PC keyboard defaults): physical Alt = Command, physical Win = Option.
//! A role key is *deferred*: its press is swallowed until we know what it is for.
//! * role + mapped key  → inject the mapped chord(s), the role never reaches Windows.
//! * role + other key   → "flush": replay the role key down, then the key (Alt+Tab keeps working).
//! * role tapped alone  → Option(Win) replays a Win tap (Start menu), Command(Alt) is swallowed.
//!
//! Caps Lock switches the input language on key *down* (no waiting for the
//! release); holding it past the threshold reverts that and turns Caps Lock on.

use crate::config::{AppClass, Compiled, ModKey};
use crate::keys::*;
use macwin_ime::PunctKey;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Out {
    Down(u16),
    Up(u16),
    /// Type one UTF-16 unit (KEYEVENTF_UNICODE down + up).
    Char(u16),
    /// Mouse button 0 = left, 1 = right, 2 = middle.
    MouseDown(u8),
    MouseUp(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    ToggleEnabled,
    ToggleIme,
    /// A key that types Chinese punctuation in Chinese mode, and itself otherwise.
    Punctuation(PunctKey),
    /// Screenshot; `true` = clipboard only.
    Capture(macwin_screenshot::CaptureMode, bool),
    /// Cmd+Shift+5: screenshot / recording toolbar (or stop recording).
    CaptureBar,
    /// Cmd+H / Cmd+M.
    Minimize,
    /// Cmd+Ctrl+Q.
    LockScreen,
    /// Space while the native snipping overlay is up: toggle window mode.
    SnipToggleWindow,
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
    /// Kind of app in the foreground (per-app shortcut tables).
    pub app: AppClass,
    /// The native snipping overlay we opened is up.
    pub snip: bool,
    /// Input comes from a remote-control tool (Mac on the other end).
    pub remote: bool,
    /// Typed by a remote-control tool through SendInput (browser-based ones).
    pub injected: bool,
}

impl Default for Ctx {
    fn default() -> Self {
        Self { time: 0, active: true, caps_on: false, app: AppClass::Default, snip: false, remote: false, injected: false }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Idle,
    /// Pressed, swallowed, Windows has not seen it.
    Held { vk: u16, used: bool },
    /// Replayed to Windows as `out`, which is down there too.
    Flushed { vk: u16, out: u16 },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    Cmd,
    Opt,
}

#[derive(Debug, Clone, Copy)]
struct CapsPress {
    t0: u32,
    /// Long press handled (or the tap only turned Caps Lock off).
    done: bool,
    /// We already switched the language on key down.
    toggled: bool,
}

pub struct Machine {
    cfg: Arc<Compiled>,
    phys: [bool; 256],
    swallow_up: [bool; 256],
    cmd: Role,
    opt: Role,
    caps: Option<CapsPress>,
    /// Time of the latest Caps Lock event.
    caps_seen: Option<u32>,
    /// Time of the latest remote Caps Lock press that counted.
    caps_remote: Option<u32>,
    /// Mouse buttons currently pressed as Ctrl+click (Cmd+click).
    ctrl_click: [bool; 3],
    /// Source of the latest event (see `Ctx::remote`).
    remote: bool,
}

/// Caps Lock events closer together than this are one press: worn switches
/// bounce, and remote tools may send a press twice.
const CAPS_BOUNCE_MS: u32 = 60;

/// Over a remote connection one click can arrive as press and release, or as a
/// press for each of the two: everything this soon after a press belongs to it.
const CAPS_REMOTE_CLICK_MS: u32 = 400;

/// What Windows gets when a role key is replayed: Command is always Alt and
/// Option always Win, so ⌘Tab switches apps on an Apple layout as well.
fn replay_vk(w: Which, vk: u16) -> u16 {
    match w {
        Which::Cmd if !is_alt(vk) => VK_LMENU,
        Which::Opt if !is_win(vk) => VK_LWIN,
        _ => vk,
    }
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
            caps_seen: None,
            caps_remote: None,
            ctrl_click: [false; 3],
            remote: false,
        }
    }

    pub fn set_config(&mut self, cfg: Arc<Compiled>) {
        self.cfg = cfg;
    }

    /// Physical keys acting as (Command, Option) for the current source.
    fn role_keys(&self) -> (ModKey, ModKey) {
        if self.remote && self.cfg.remote_mac {
            (ModKey::Win, ModKey::Alt)
        } else {
            (self.cfg.cmd_key, self.cfg.option_key)
        }
    }

    /// The input source changed: re-read ⌘/⌥ that are held but not yet acted on.
    fn set_source(&mut self, remote: bool) {
        if self.remote == remote {
            return;
        }
        self.remote = remote;
        let held = [std::mem::replace(&mut self.cmd, Role::Idle), std::mem::replace(&mut self.opt, Role::Idle)];
        for (w, r) in [Which::Cmd, Which::Opt].into_iter().zip(held) {
            match r {
                Role::Held { vk, used } => match self.role_of(vk) {
                    Some(n) => *self.role_mut(n) = Role::Held { vk, used },
                    // Not a role any more: Windows never saw it go down.
                    None => self.swallow_up[vk as usize] = true,
                },
                Role::Flushed { .. } => *self.role_mut(w) = r,
                Role::Idle => {}
            }
        }
    }

    fn role_of(&self, vk: u16) -> Option<Which> {
        let (cmd, opt) = self.role_keys();
        if key_matches(cmd, vk) {
            Some(Which::Cmd)
        } else if key_matches(opt, vk) {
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
        let (cmd, opt) = self.role_keys();
        let roles = [cmd, opt];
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
        self.set_source(ctx.remote);
        if is_down {
            let repeat = self.phys[i];
            self.phys[i] = true;
            let mut d = self.on_down(vk, repeat, ctx);
            // Input methods take a Shift press with no key in between as "switch
            // language". The key was swallowed, so show them a neutral one.
            let ours = !d.pass && !repeat && ctx.active && !matches!(d.action, Some(Action::Punctuation(..)));
            if ours && self.down(&[VK_LSHIFT, VK_RSHIFT]) {
                d.inject.splice(0..0, [Out::Down(VK_MASK), Out::Up(VK_MASK)]);
            }
            d
        } else {
            self.phys[i] = false;
            self.on_up(vk, ctx)
        }
    }

    /// Notes a Caps Lock event; was it part of the one just before?
    fn caps_bounced(&mut self, time: u32) -> bool {
        self.caps_seen.replace(time).is_some_and(|t| time.wrapping_sub(t) < CAPS_BOUNCE_MS)
    }

    /// Is a remote Caps Lock event the start of a new click?
    fn remote_click(&mut self, time: u32) -> bool {
        let new = self.caps_remote.is_none_or(|t| time.wrapping_sub(t) >= CAPS_REMOTE_CLICK_MS);
        if new {
            self.caps_remote = Some(time);
        }
        new
    }

    /// Caps Lock from a tool that does not report holding: switch, or end Caps Lock.
    fn remote_caps(&mut self, ctx: Ctx) -> Decision {
        if !self.remote_click(ctx.time) {
            Decision::block()
        } else if ctx.caps_on {
            Decision::inject(caps_tap())
        } else {
            Decision::action(Action::ToggleIme)
        }
    }

    /// The key as Chinese punctuation, if it can be that right now.
    fn punctuation(&self, vk: u16, ctx: Ctx) -> Option<PunctKey> {
        if !ctx.active || !self.cfg.mac_punctuation || ctx.caps_on || self.cmd != Role::Idle {
            return None;
        }
        let shift = [VK_LSHIFT, VK_RSHIFT].into_iter().find(|&s| self.phys[s as usize]);
        let option = matches!(self.opt, Role::Held { .. });
        if (self.opt != Role::Idle && !option) || self.passthrough_mods() & !m::SHIFT != 0 {
            return None;
        }
        // ⌥⇧, falls back to the Option symbol, so those must be on.
        if option && !self.cfg.opt_chars.contains_key(&(vk, shift.is_some())) {
            return None;
        }
        macwin_ime::mac_punctuation(vk, shift.is_some(), option).map(|_| PunctKey { vk, shift, option })
    }

    fn mark_used(&mut self) {
        for w in [Which::Cmd, Which::Opt] {
            if let Role::Held { vk, .. } = *self.role_mut(w) {
                *self.role_mut(w) = Role::Held { vk, used: true };
            }
        }
    }

    fn swallow(&mut self, vk: u16) {
        self.mark_used();
        self.swallow_up[vk as usize] = true;
    }

    /// Per-app table first, then the default one.
    fn lookup(&self, app: AppClass, c: Chord) -> Option<&Vec<Chord>> {
        if app != AppClass::Default {
            if let Some(s) = self.cfg.app_map.get(&(app, c)) {
                return Some(s);
            }
        }
        self.cfg.map.get(&c)
    }

    fn on_down(&mut self, vk: u16, repeat: bool, ctx: Ctx) -> Decision {
        // 1. Global toggle hotkey works even while disabled.
        if let Some(hk) = self.cfg.hotkey {
            if vk == hk.vk && !repeat && self.phys_mods() == hk.mods {
                self.swallow(vk);
                return Decision::action(Action::ToggleEnabled);
            }
        }
        if let Some(key) = self.punctuation(vk, ctx) {
            self.swallow(vk);
            return Decision::action(Action::Punctuation(key));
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
                Role::Flushed { vk: held, out } if held == vk && out != vk => Decision::block(),
                Role::Flushed { .. } => Decision::pass(),
            };
        }

        // 3. Caps Lock: switch on press, revert + Caps Lock on long press.
        if vk == VK_CAPITAL && self.cfg.caps_lock_switch {
            let bounce = self.caps_bounced(ctx.time);
            if ctx.injected {
                return self.remote_caps(ctx);
            }
            let same_click = ctx.remote && !self.remote_click(ctx.time);
            if (bounce || same_click) && self.caps.is_none() {
                self.caps = Some(CapsPress { t0: ctx.time, done: true, toggled: false });
                return Decision::block();
            }
            return match self.caps.as_mut() {
                None => {
                    if ctx.caps_on {
                        // macOS: a tap while Caps Lock is on just turns it off.
                        self.caps = Some(CapsPress { t0: ctx.time, done: true, toggled: false });
                        Decision::inject(caps_tap())
                    } else {
                        self.caps = Some(CapsPress { t0: ctx.time, done: false, toggled: true });
                        Decision::action(Action::ToggleIme)
                    }
                }
                Some(p) => {
                    if !p.done && ctx.time.wrapping_sub(p.t0) >= self.cfg.tap_threshold_ms {
                        p.done = true;
                        let revert = p.toggled.then_some(Action::ToggleIme);
                        Decision { pass: false, inject: caps_tap(), action: revert }
                    } else {
                        Decision::block()
                    }
                }
            };
        }

        // 4. Plain modifiers pass through untouched.
        if is_modifier(vk) {
            return Decision::pass();
        }

        let cmd_on = self.cmd != Role::Idle;
        let opt_on = self.opt != Role::Idle;
        let phys = self.passthrough_mods() & (m::CTRL | m::SHIFT | m::ALT | m::WIN);

        // 5. Space in the native snipping overlay: rectangle ⇄ window (like Cmd+Shift+4, Space).
        if ctx.snip && vk == VK_SPACE && !cmd_on && !opt_on && phys == 0 {
            self.swallow(vk);
            return Decision::action(Action::SnipToggleWindow);
        }

        // Cmd+Shift+3/4/5 never leave a Mac (it takes its own screenshot), so a remote
        // session also has Ctrl+Shift+3/4/5.
        if ctx.remote && self.cfg.remote_mac && !cmd_on && !opt_on && phys == m::CTRL | m::SHIFT && matches!(vk, 0x33..=0x35) {
            if let Some(&a) = self.cfg.actions.get(&Chord::new(m::CMD | m::SHIFT, vk)) {
                self.swallow(vk);
                return Decision::action(a);
            }
        }

        // 6. No Mac role held: physical Ctrl keys (Ctrl+Space, Ctrl+A/E…, Ctrl+←/→).
        if !cmd_on && !opt_on {
            if phys & m::CTRL != 0 && phys & (m::ALT | m::WIN) == 0 {
                let exact = Chord::new(phys, vk);
                if let Some(&a) = self.cfg.ctrl_actions.get(&exact) {
                    self.swallow(vk);
                    return Decision::action(a);
                }
                let text_ok = ctx.app != AppClass::Terminal;
                let get = |c: Chord| {
                    self.cfg
                        .ctrl_sys
                        .get(&c)
                        .or_else(|| if text_ok { self.cfg.ctrl_text.get(&c) } else { None })
                };
                let found = get(exact).map(|s| (s.clone(), exact)).or_else(|| {
                    let loose = Chord::new(phys & !m::SHIFT, vk);
                    (phys & m::SHIFT != 0).then(|| get(loose).map(|s| (s.clone(), loose))).flatten()
                });
                if let Some((seq, from)) = found {
                    self.swallow(vk);
                    return Decision::inject(self.emit(&seq, from.mods));
                }
            }
            return Decision::pass();
        }

        // 7. Command / Option combos.
        let roles = if cmd_on { m::CMD } else { 0 } | if opt_on { m::OPT } else { 0 };
        let mut exact = Chord::new(roles | phys, vk);
        let mac_client = ctx.remote && self.cfg.remote_mac;
        if mac_client && exact == Chord::new(m::OPT, VK_SPACE) {
            // ⌘Space opens the Mac's own Spotlight; ⌥Space is free.
            exact = Chord::new(m::CMD, VK_SPACE);
        }
        if let Some(&a) = self.cfg.actions.get(&exact) {
            self.swallow(vk);
            return Decision::action(a);
        }
        let found = self.lookup(ctx.app, exact).map(|s| (s.clone(), exact)).or_else(|| {
            // Fall back to ignoring Shift, which then stays held: Cmd+Shift+← = Shift+Home.
            if phys & m::SHIFT != 0 {
                let loose = Chord::new(roles | (phys & !m::SHIFT), vk);
                self.lookup(ctx.app, loose).map(|s| (s.clone(), loose))
            } else {
                None
            }
        });
        if let Some((seq, from)) = found {
            self.swallow(vk);
            return Decision::inject(self.emit(&seq, from.mods));
        }

        // 8. Option+key types the Mac special character (å ∫ ç …).
        if opt_on && !cmd_on && phys & (m::CTRL | m::ALT | m::WIN) == 0 {
            if let Some(&ch) = self.cfg.opt_chars.get(&(vk, phys & m::SHIFT != 0)) {
                self.swallow(vk);
                return Decision::inject(self.wrap_flushed(vec![Out::Char(ch)]));
            }
        }

        // 9. Not ours: replay deferred role keys first so Windows sees e.g. Alt+Tab.
        let mut out = Vec::new();
        for w in [Which::Cmd, Which::Opt] {
            if let Role::Held { vk: rvk, .. } = *self.role_mut(w) {
                // ⌘Tab never leaves a Mac either: remotely ⌥Tab switches apps too.
                let rout = if mac_client && w == Which::Opt && vk == VK_TAB { VK_LMENU } else { replay_vk(w, rvk) };
                out.push(Out::Down(rout));
                *self.role_mut(w) = Role::Flushed { vk: rvk, out: rout };
            }
        }
        if out.is_empty() {
            return Decision::pass();
        }
        out.push(Out::Down(vk));
        Decision::inject(out)
    }

    fn flushed(&self) -> Vec<u16> {
        [self.cmd, self.opt]
            .iter()
            .filter_map(|r| if let Role::Flushed { out, .. } = r { Some(*out) } else { None })
            .collect()
    }

    /// Lift flushed role keys (down in Windows) around `body`, masking their re-press.
    fn wrap_flushed(&self, body: Vec<Out>) -> Vec<Out> {
        let flushed = self.flushed();
        if flushed.is_empty() {
            return body;
        }
        let mut out: Vec<Out> = flushed.iter().map(|&f| Out::Up(f)).collect();
        out.extend(body);
        for &f in &flushed {
            out.extend([Out::Down(f), Out::Down(VK_MASK), Out::Up(VK_MASK)]);
        }
        out
    }

    /// Build the injection for a mapped chord sequence.
    fn emit(&self, seq: &[Chord], from_mods: u8) -> Vec<Out> {
        let mut out = Vec::new();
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
            if lift & m::SHIFT != 0 {
                // Its release must not look like a lone Shift tap to the IME.
                out.extend([Out::Down(VK_MASK), Out::Up(VK_MASK)]);
            }
        }
        self.wrap_flushed(out)
    }

    fn on_up(&mut self, vk: u16, ctx: Ctx) -> Decision {
        if self.swallow_up[vk as usize] {
            self.swallow_up[vk as usize] = false;
            return Decision::block();
        }

        // Whichever role this key took when it went down (the source may have changed since).
        for w in [Which::Cmd, Which::Opt] {
            match *self.role_mut(w) {
                Role::Held { vk: held, used } if held == vk => {
                    *self.role_mut(w) = Role::Idle;
                    if !used && is_win(vk) && w == Which::Opt {
                        // Lone Option(Win) tap keeps opening Start.
                        return Decision::inject(vec![Out::Down(vk), Out::Up(vk)]);
                    }
                    return Decision::block();
                }
                Role::Flushed { vk: held, out } if held == vk => {
                    *self.role_mut(w) = Role::Idle;
                    return if out == vk { Decision::pass() } else { Decision::inject(vec![Out::Up(out)]) };
                }
                _ => {}
            }
        }

        if vk == VK_CAPITAL {
            self.caps_bounced(ctx.time);
            if ctx.injected && ctx.active && self.cfg.caps_lock_switch {
                // A browser on a Mac reports Caps Lock as "down" when the light goes on and
                // "up" when it goes off: a late release is the next press.
                return self.remote_caps(ctx);
            }
            if let Some(p) = self.caps.take() {
                if !p.done && ctx.time.wrapping_sub(p.t0) >= self.cfg.tap_threshold_ms {
                    // Held long enough without auto-repeat reaching us: it was a long press.
                    return Decision { pass: false, inject: caps_tap(), action: p.toggled.then_some(Action::ToggleIme) };
                }
                return Decision::block();
            }
        }
        Decision::pass()
    }

    /// Role keys held but hidden from apps. Windows' own key state still counts
    /// them as down, which shell shortcuts (Win+S, Win+PrintScreen…) see — so
    /// the runtime lifts them before injecting anything.
    pub fn held_roles(&self) -> Vec<u16> {
        let shown = self.flushed();
        [self.cmd, self.opt]
            .iter()
            .filter_map(|r| match *r {
                Role::Held { vk, .. } => Some(vk),
                // Replayed as another key: the physical one is still hidden.
                Role::Flushed { vk, out } if out != vk => Some(vk),
                _ => None,
            })
            .filter(|vk| !shown.contains(vk))
            .collect()
    }

    /// Mouse buttons: Cmd+click → Ctrl+click (open in new tab, multi-select…).
    pub fn on_mouse(&mut self, button: u8, down: bool, ctx: Ctx) -> Decision {
        let b = button.min(2) as usize;
        if !ctx.injected {
            // Mouse utilities inject clicks too: those say nothing about the keyboard.
            self.set_source(ctx.remote);
        }
        if !down {
            if self.ctrl_click[b] {
                self.ctrl_click[b] = false;
                return Decision::inject(vec![Out::MouseUp(button), Out::Up(VK_LCONTROL)]);
            }
            return Decision::pass();
        }
        if ctx.active && self.cfg.cmd_click && matches!(self.cmd, Role::Held { .. }) && self.passthrough_mods() & m::CTRL == 0 {
            self.mark_used();
            self.ctrl_click[b] = true;
            return Decision::inject(vec![Out::Down(VK_LCONTROL), Out::MouseDown(button)]);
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
        Ctx { time, ..Default::default() }
    }
    fn app(time: u32, app: AppClass) -> Ctx {
        Ctx { time, app, ..Default::default() }
    }
    const A: u16 = 0x41;
    const C: u16 = 0x43;
    const E: u16 = 0x45;
    const H: u16 = 0x48;
    const M: u16 = 0x4D;
    const Q: u16 = 0x51;
    const T: u16 = 0x54;
    const Z: u16 = 0x5A;

    fn ctrl(v: u16) -> Vec<Out> {
        vec![Down(VK_LCONTROL), Down(v), Up(v), Up(VK_LCONTROL)]
    }

    /// Shown to the IME so a swallowed Shift+key is not a lone Shift tap.
    fn masked() -> Vec<Out> {
        vec![Down(VK_MASK), Up(VK_MASK)]
    }

    #[test]
    fn bouncing_caps_key_switches_once() {
        let mut mc = machine();
        assert_eq!(mc.on_key(VK_CAPITAL, true, ctx(0)).action, Some(Action::ToggleIme));
        mc.on_key(VK_CAPITAL, false, ctx(90));
        assert_eq!(mc.on_key(VK_CAPITAL, true, ctx(98)), Decision::block());
        assert_eq!(mc.on_key(VK_CAPITAL, false, ctx(105)), Decision::block());
        assert_eq!(mc.on_key(VK_CAPITAL, true, ctx(300)).action, Some(Action::ToggleIme));
    }

    #[test]
    fn caps_from_a_mac_browser_switches_on_every_edge() {
        let mut mc = machine();
        let web = |t| Ctx { injected: true, ..remote(t) };
        let toggle = || Decision::action(Action::ToggleIme);
        assert_eq!(mc.on_key(VK_CAPITAL, true, web(0)), toggle()); // light on
        assert_eq!(mc.on_key(VK_CAPITAL, false, web(5000)), toggle()); // light off
        assert_eq!(mc.on_key(VK_CAPITAL, true, web(5500)), toggle());
        assert_eq!(mc.on_key(VK_CAPITAL, false, web(6000)), toggle());
        // On-screen keyboard: down and up together are one press.
        assert_eq!(mc.on_key(VK_CAPITAL, true, web(9000)), toggle());
        assert_eq!(mc.on_key(VK_CAPITAL, false, web(9001)), Decision::block());
    }

    #[test]
    fn one_remote_click_switches_once() {
        let toggle = || Decision::action(Action::ToggleIme);
        // Press and release reported like an ordinary key.
        let mut mc = machine();
        let web = |t| Ctx { injected: true, ..remote(t) };
        for t in [0, 1000, 2000] {
            assert_eq!(mc.on_key(VK_CAPITAL, true, web(t)), toggle());
            assert_eq!(mc.on_key(VK_CAPITAL, false, web(t + 180)), Decision::block());
        }
        // A whole tap for the press and another for the release (virtual keyboard).
        let mut mc = machine();
        for t in [0, 1000, 2000] {
            assert_eq!(mc.on_key(VK_CAPITAL, true, remote(t)), toggle());
            assert_eq!(mc.on_key(VK_CAPITAL, false, remote(t)), Decision::block());
            assert_eq!(mc.on_key(VK_CAPITAL, true, remote(t + 150)), Decision::block());
            assert_eq!(mc.on_key(VK_CAPITAL, false, remote(t + 150)), Decision::block());
        }
    }

    #[test]
    fn remote_session_has_ctrl_shift_captures() {
        use macwin_screenshot::CaptureMode;
        let mut mc = Machine::new(Arc::new(Compiled::from_config(&EngineConfig::default()).0.with_capture_hotkeys(true)));
        mc.on_key(VK_LCONTROL, true, remote(0));
        mc.on_key(VK_LSHIFT, true, remote(1));
        for (vk, want) in [
            (0x33, Action::Capture(CaptureMode::Fullscreen, false)),
            (0x34, Action::Capture(CaptureMode::Region, false)),
            (0x35, Action::CaptureBar),
        ] {
            assert_eq!(mc.on_key(vk, true, remote(2)).action, Some(want));
            assert_eq!(mc.on_key(vk, false, remote(3)), Decision::block());
        }
        // The local keyboard keeps Windows' Ctrl+Shift+4.
        assert!(mc.on_key(0x34, true, ctx(4)).pass);
    }

    #[test]
    fn shift_punctuation_goes_to_the_ime_thread() {
        let mut mc = machine();
        mc.on_key(VK_LSHIFT, true, ctx(0));
        let key = |vk, shift, option| Decision::action(Action::Punctuation(PunctKey { vk, shift, option }));
        let want = || key(0xBC, Some(VK_LSHIFT), false);
        assert_eq!(mc.on_key(0xBC, true, ctx(1)), want());
        assert_eq!(mc.on_key(0xBC, true, ctx(500)), want()); // auto-repeat
        assert_eq!(mc.on_key(0xBC, false, ctx(510)), Decision::block());
        mc.on_key(VK_LSHIFT, false, ctx(520));
        assert!(mc.on_key(0xBC, true, ctx(530)).pass);
        mc.on_key(0xBC, false, ctx(540));
        // With Ctrl it is a shortcut, not punctuation.
        mc.on_key(VK_LSHIFT, true, ctx(550));
        mc.on_key(VK_LCONTROL, true, ctx(560));
        assert!(mc.on_key(0xBC, true, ctx(570)).pass);
        mc.on_key(0xBC, false, ctx(571));
        mc.on_key(VK_LCONTROL, false, ctx(572));
        // ⌥⇧, = 《
        mc.on_key(VK_LWIN, true, ctx(580));
        assert_eq!(mc.on_key(0xBC, true, ctx(581)).action, key(0xBC, Some(VK_LSHIFT), true).action);
        mc.on_key(0xBC, false, ctx(582));
        mc.on_key(VK_LWIN, false, ctx(583));
        mc.on_key(VK_LSHIFT, false, ctx(584));
        // 、 needs no Shift; with Caps Lock on everything is English.
        assert_eq!(mc.on_key(0xDC, true, ctx(590)), key(0xDC, None, false));
        mc.on_key(0xDC, false, ctx(591));
        assert!(mc.on_key(0xDC, true, Ctx { caps_on: true, ..ctx(600) }).pass);
    }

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
        assert_eq!(d.inject, ctrl(C));
        assert_eq!(mc.on_key(C, false, ctx(20)), Decision::block());
        // Alt was never seen by Windows, so its release is swallowed too.
        assert_eq!(mc.on_key(VK_LMENU, false, ctx(30)), Decision::block());
    }

    #[test]
    fn every_letter_maps_like_macos() {
        let mut mc = machine();
        mc.on_key(VK_LMENU, true, ctx(0));
        assert_eq!(mc.on_key(T, true, ctx(1)).inject, ctrl(T));
        mc.on_key(T, false, ctx(2));
        // Cmd+Shift+T keeps Shift: Ctrl+Shift+T (reopen tab).
        mc.on_key(VK_LSHIFT, true, ctx(3));
        assert_eq!(mc.on_key(T, true, ctx(4)).inject, [masked(), ctrl(T)].concat());
        mc.on_key(T, false, ctx(5));
        // Cmd+Shift+Z → Ctrl+Y (redo), Shift lifted.
        assert_eq!(
            mc.on_key(Z, true, ctx(6)).inject,
            [masked(), vec![Up(VK_LSHIFT), Down(VK_LCONTROL), Down(0x59), Up(0x59), Up(VK_LCONTROL), Down(VK_LSHIFT)], masked()].concat()
        );
    }

    #[test]
    fn cmd_q_is_alt_f4_and_cmd_h_minimizes() {
        let mut mc = machine();
        mc.on_key(VK_RMENU, true, ctx(0));
        let d = mc.on_key(Q, true, ctx(1));
        assert_eq!(d.inject, vec![Down(VK_LMENU), Down(VK_F4), Up(VK_F4), Up(VK_LMENU)]);
        mc.on_key(Q, false, ctx(2));
        assert_eq!(mc.on_key(H, true, ctx(3)).action, Some(Action::Minimize));
    }

    #[test]
    fn terminal_gets_shifted_copy_paste() {
        let mut mc = machine();
        mc.on_key(VK_LMENU, true, app(0, AppClass::Terminal));
        assert_eq!(
            mc.on_key(C, true, app(1, AppClass::Terminal)).inject,
            vec![Down(VK_LCONTROL), Down(VK_LSHIFT), Down(C), Up(C), Up(VK_LSHIFT), Up(VK_LCONTROL)]
        );
    }

    #[test]
    fn explorer_cmd_backspace_deletes_file() {
        let mut mc = machine();
        mc.on_key(VK_LMENU, true, app(0, AppClass::Explorer));
        assert_eq!(mc.on_key(VK_BACK, true, app(1, AppClass::Explorer)).inject, vec![Down(VK_DELETE), Up(VK_DELETE)]);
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
        let mut want = vec![Up(VK_LMENU)];
        want.extend(ctrl(C));
        want.extend([Down(VK_LMENU), Down(VK_MASK), Up(VK_MASK)]);
        assert_eq!(d.inject, want);
    }

    #[test]
    fn shift_stays_for_selection() {
        let mut mc = machine();
        assert!(mc.on_key(VK_LSHIFT, true, ctx(0)).pass);
        mc.on_key(VK_LMENU, true, ctx(1));
        let d = mc.on_key(VK_LEFT, true, ctx(2));
        assert_eq!(d.inject, [masked(), vec![Down(VK_HOME), Up(VK_HOME)]].concat());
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
        assert_eq!(d.inject, ctrl(VK_RIGHT));
        mc.on_key(VK_RIGHT, false, ctx(2));
        assert_eq!(mc.on_key(VK_LWIN, false, ctx(3)), Decision::block());

        mc.on_key(VK_LWIN, true, ctx(10));
        let d = mc.on_key(VK_LWIN, false, ctx(20));
        assert_eq!(d.inject, vec![Down(VK_LWIN), Up(VK_LWIN)]);
    }

    #[test]
    fn option_letter_types_mac_symbol() {
        let mut mc = machine();
        mc.on_key(VK_LWIN, true, ctx(0));
        assert_eq!(mc.on_key(C, true, ctx(1)).inject, vec![Char('ç' as u16)]);
        mc.on_key(C, false, ctx(2));
        mc.on_key(VK_LSHIFT, true, ctx(3));
        assert_eq!(mc.on_key(A, true, ctx(4)).inject, [masked(), vec![Char('Å' as u16)]].concat());
    }

    #[test]
    fn option_symbol_then_typing_continues() {
        let mut mc = machine();
        mc.on_key(VK_LWIN, true, ctx(0));
        assert_eq!(mc.on_key(C, true, ctx(1)).inject, vec![Char('ç' as u16)]);
        assert_eq!(mc.on_key(C, false, ctx(2)), Decision::block());
        assert_eq!(mc.on_key(VK_LWIN, false, ctx(3)), Decision::block());
        // VK_PACKET (IME / unicode input) and plain keys pass afterwards.
        assert!(mc.on_key(0xE7, true, ctx(4)).pass);
        assert!(mc.on_key(0xE7, false, ctx(5)).pass);
        assert!(mc.on_key(0x42, true, ctx(6)).pass);
    }

    #[test]
    fn option_g_is_left_to_game_bar() {
        let mut mc = machine();
        mc.on_key(VK_LWIN, true, ctx(0));
        assert_eq!(mc.on_key(0x47, true, ctx(1)).inject, vec![Down(VK_LWIN), Down(0x47)]);
    }

    #[test]
    fn option_symbols_can_be_turned_off() {
        let c = EngineConfig { option_chars: false, ..Default::default() };
        let mut mc = Machine::new(Arc::new(Compiled::from_config(&c).0));
        mc.on_key(VK_LWIN, true, ctx(0));
        assert_eq!(mc.on_key(E, true, ctx(1)).inject, vec![Down(VK_LWIN), Down(E)]);
    }

    #[test]
    fn physical_ctrl_text_keys_except_in_terminals() {
        let mut mc = machine();
        mc.on_key(VK_LCONTROL, true, ctx(0));
        assert_eq!(
            mc.on_key(A, true, ctx(1)).inject,
            vec![Up(VK_LCONTROL), Down(VK_HOME), Up(VK_HOME), Down(VK_LCONTROL)]
        );
        mc.on_key(A, false, ctx(2));
        // Ctrl+C stays Ctrl+C.
        assert!(mc.on_key(C, true, ctx(3)).pass);
        mc.on_key(C, false, ctx(4));
        // Terminals keep readline's own Ctrl+A.
        assert!(mc.on_key(A, true, app(5, AppClass::Terminal)).pass);
        mc.on_key(A, false, ctx(6));
        // Ctrl+Space switches the input language (macOS default).
        assert_eq!(mc.on_key(VK_SPACE, true, ctx(7)).action, Some(Action::ToggleIme));
    }

    #[test]
    fn caps_switches_on_press_and_hold_turns_caps_on() {
        let mut mc = machine();
        // Tap: language switches immediately on press, release does nothing.
        assert_eq!(mc.on_key(VK_CAPITAL, true, ctx(0)).action, Some(Action::ToggleIme));
        assert_eq!(mc.on_key(VK_CAPITAL, false, ctx(100)), Decision::block());

        // Hold without auto-repeat: on release, revert language + Caps Lock on.
        assert_eq!(mc.on_key(VK_CAPITAL, true, ctx(1000)).action, Some(Action::ToggleIme));
        let d = mc.on_key(VK_CAPITAL, false, ctx(1500));
        assert_eq!(d.inject, caps_tap());
        assert_eq!(d.action, Some(Action::ToggleIme));

        // Hold with auto-repeat: fires once past the threshold, release does nothing more.
        mc.on_key(VK_CAPITAL, true, ctx(2000));
        assert_eq!(mc.on_key(VK_CAPITAL, true, ctx(2100)), Decision::block());
        let d = mc.on_key(VK_CAPITAL, true, ctx(2600));
        assert_eq!((d.inject, d.action), (caps_tap(), Some(Action::ToggleIme)));
        assert_eq!(mc.on_key(VK_CAPITAL, true, ctx(2650)), Decision::block());
        assert_eq!(mc.on_key(VK_CAPITAL, false, ctx(2700)), Decision::block());
    }

    #[test]
    fn caps_tap_while_caps_on_turns_it_off() {
        let mut mc = machine();
        let on = Ctx { caps_on: true, ..ctx(0) };
        let d = mc.on_key(VK_CAPITAL, true, on);
        assert_eq!((d.inject, d.action), (caps_tap(), None));
        assert_eq!(mc.on_key(VK_CAPITAL, false, on), Decision::block());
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
    fn apple_layout_swaps_roles() {
        let c = EngineConfig { cmd_key: ModKey::Win, option_key: ModKey::Alt, ..Default::default() };
        let mut mc = Machine::new(Arc::new(Compiled::from_config(&c).0));
        mc.on_key(VK_LWIN, true, ctx(0));
        assert_eq!(mc.on_key(C, true, ctx(1)).inject, ctrl(C));
    }

    fn remote(time: u32) -> Ctx {
        Ctx { time, remote: true, ..Default::default() }
    }

    #[test]
    fn remote_mac_uses_win_as_cmd_next_to_a_local_pc_keyboard() {
        let mut mc = machine();
        mc.on_key(VK_LWIN, true, remote(0));
        assert_eq!(mc.on_key(C, true, remote(1)).inject, ctrl(C));
        assert_eq!(mc.on_key(C, false, remote(2)), Decision::block());
        assert_eq!(mc.on_key(VK_LWIN, false, remote(3)), Decision::block());
        // A lone ⌘ does nothing (no Start menu), as on a Mac.
        mc.on_key(VK_LWIN, true, remote(4));
        assert_eq!(mc.on_key(VK_LWIN, false, remote(5)), Decision::block());
        // ⌥C
        mc.on_key(VK_LMENU, true, remote(6));
        assert_eq!(mc.on_key(C, true, remote(7)).inject, vec![Char('ç' as u16)]);
        mc.on_key(C, false, remote(8));
        mc.on_key(VK_LMENU, false, remote(9));
        // The local keyboard keeps Alt = ⌘.
        mc.on_key(VK_LMENU, true, ctx(10));
        assert_eq!(mc.on_key(C, true, ctx(11)).inject, ctrl(C));
    }

    #[test]
    fn remote_cmd_tab_is_alt_tab() {
        let mut mc = machine();
        mc.on_key(VK_LWIN, true, remote(0));
        assert_eq!(mc.on_key(VK_TAB, true, remote(1)).inject, vec![Down(VK_LMENU), Down(VK_TAB)]);
        // Win is hidden from apps but not from the shell: it must be lifted.
        assert_eq!(mc.held_roles(), vec![VK_LWIN]);
        assert!(mc.on_key(VK_TAB, false, remote(2)).pass);
        assert!(mc.on_key(VK_TAB, true, remote(3)).pass);
        assert!(mc.on_key(VK_TAB, false, remote(4)).pass);
        assert_eq!(mc.on_key(VK_LWIN, false, remote(5)).inject, vec![Up(VK_LMENU)]);
        assert!(mc.on_key(C, true, remote(6)).pass);
    }

    #[test]
    fn remote_option_stands_in_for_keys_the_mac_keeps() {
        let mut mc = machine();
        mc.on_key(VK_LMENU, true, remote(0));
        assert_eq!(mc.on_key(VK_TAB, true, remote(1)).inject, vec![Down(VK_LMENU), Down(VK_TAB)]);
        assert!(mc.on_key(VK_TAB, false, remote(2)).pass);
        assert!(mc.on_key(VK_LMENU, false, remote(3)).pass);
        mc.on_key(VK_LMENU, true, remote(4));
        assert_eq!(mc.on_key(VK_SPACE, true, remote(5)).inject, vec![Down(VK_LWIN), Down(0x53), Up(0x53), Up(VK_LWIN)]);
        mc.on_key(VK_SPACE, false, remote(6));
        assert_eq!(mc.on_key(VK_LMENU, false, remote(7)), Decision::block());
        // The local Option key keeps its Windows meaning (Win+Tab).
        mc.on_key(VK_LWIN, true, ctx(10));
        assert_eq!(mc.on_key(VK_TAB, true, ctx(11)).inject, vec![Down(VK_LWIN), Down(VK_TAB)]);
    }

    #[test]
    fn held_cmd_is_reread_when_the_source_turns_out_remote() {
        let mut mc = machine();
        mc.on_key(VK_LWIN, true, ctx(0)); // still looked local: Option
        assert_eq!(mc.on_key(C, true, remote(1)).inject, ctrl(C));
        mc.on_key(C, false, remote(2));
        // …and its release is recognised even if the source flips back.
        assert_eq!(mc.on_key(VK_LWIN, false, ctx(3)), Decision::block());
        assert!(mc.on_key(C, true, ctx(4)).pass);
    }

    #[test]
    fn remote_mac_can_be_turned_off() {
        let c = EngineConfig { remote_mac: false, ..Default::default() };
        let mut mc = Machine::new(Arc::new(Compiled::from_config(&c).0));
        mc.on_key(VK_LMENU, true, remote(0));
        assert_eq!(mc.on_key(C, true, remote(1)).inject, ctrl(C));
    }

    #[test]
    fn cmd_shift_4_triggers_region_capture() {
        use macwin_screenshot::CaptureMode;
        let mut mc = Machine::new(Arc::new(Compiled::from_config(&EngineConfig::default()).0.with_capture_hotkeys(true)));
        assert!(mc.on_key(VK_LSHIFT, true, ctx(0)).pass);
        mc.on_key(VK_LMENU, true, ctx(1));
        let d = mc.on_key(0x34, true, ctx(2));
        assert_eq!(d.action, Some(Action::Capture(CaptureMode::Region, false)));
        assert!(d.inject == masked() && !d.pass);
        assert_eq!(mc.on_key(0x34, false, ctx(3)), Decision::block());
        assert_eq!(mc.on_key(VK_LMENU, false, ctx(4)), Decision::block());
        // Ctrl variant = clipboard only.
        mc.on_key(VK_LCONTROL, true, ctx(5));
        mc.on_key(VK_LMENU, true, ctx(6));
        assert_eq!(mc.on_key(0x33, true, ctx(7)).action, Some(Action::Capture(CaptureMode::Fullscreen, true)));
    }

    #[test]
    fn space_in_native_snip_switches_to_window_mode() {
        let mut mc = machine();
        let snip = Ctx { snip: true, ..ctx(0) };
        assert_eq!(mc.on_key(VK_SPACE, true, snip).action, Some(Action::SnipToggleWindow));
        assert_eq!(mc.on_key(VK_SPACE, false, snip), Decision::block());
        assert!(mc.on_key(VK_SPACE, true, ctx(1)).pass);
    }

    #[test]
    fn cmd_click_is_ctrl_click() {
        let mut mc = machine();
        mc.on_key(VK_LMENU, true, ctx(0));
        assert_eq!(mc.on_mouse(0, true, ctx(1)).inject, vec![Down(VK_LCONTROL), MouseDown(0)]);
        assert_eq!(mc.on_mouse(0, false, ctx(2)).inject, vec![MouseUp(0), Up(VK_LCONTROL)]);
        assert_eq!(mc.on_key(VK_LMENU, false, ctx(3)), Decision::block());
        assert!(mc.on_mouse(0, true, ctx(4)).pass);
    }
}
