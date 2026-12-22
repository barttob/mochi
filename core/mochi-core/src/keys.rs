//! Turns raw key presses into the shortcuts Mochi catches (Win tap, Alt+Tab, the volume keys, Caps Lock), and decides
//! what Windows still sees.
//!
//! Windows opens Start when Win is pressed and released alone, and activates a menu bar when Alt is. To take a
//! shortcut over without breaking every other one (Win+E, Alt+F4), keys are passed on as they arrive, and only the
//! final release is replaced by a masking key followed by the release (`Verdict::MaskedRelease`).

/// Virtual-key codes this module cares about.
pub mod vk {
    pub const TAB: u16 = 0x09;
    pub const SHIFT: u16 = 0x10;
    pub const CONTROL: u16 = 0x11;
    pub const MENU: u16 = 0x12;
    pub const CAPITAL: u16 = 0x14;
    pub const ESCAPE: u16 = 0x1B;
    pub const DIGIT_0: u16 = 0x30;
    pub const DIGIT_9: u16 = 0x39;
    pub const LWIN: u16 = 0x5B;
    pub const RWIN: u16 = 0x5C;
    pub const F24: u16 = 0x87;
    pub const LSHIFT: u16 = 0xA0;
    pub const RSHIFT: u16 = 0xA1;
    pub const LCONTROL: u16 = 0xA2;
    pub const RCONTROL: u16 = 0xA3;
    pub const LMENU: u16 = 0xA4;
    pub const RMENU: u16 = 0xA5;
    pub const VOLUME_MUTE: u16 = 0xAD;
    pub const VOLUME_DOWN: u16 = 0xAE;
    pub const VOLUME_UP: u16 = 0xAF;
    /// Unassigned key sent between a modifier press and its release so Windows does not see a lone tap.
    pub const MASK: u16 = 0xE8;
}

/// One key event as the keyboard hook reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyInput {
    pub vk: u16,
    pub down: bool,
}

impl KeyInput {
    pub const fn down(vk: u16) -> Self {
        Self { vk, down: true }
    }

    pub const fn up(vk: u16) -> Self {
        Self { vk, down: false }
    }
}

/// Shortcuts Mochi takes over from Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    /// Win pressed and released with no other key in between.
    WinTap,
    /// Tab pressed while Alt is held; `reverse` when Shift is held too, `sticky` when Ctrl is (Ctrl+Alt+Tab keeps
    /// the switcher open after Alt is released).
    AltTab {
        reverse: bool,
        sticky: bool,
    },
    /// Alt released after one or more `AltTab`: switch to the chosen window.
    AltTabCommit,
    /// Escape pressed during Alt+Tab: close the switcher without switching.
    AltTabCancel,
    /// A volume key, kept from Windows so its own volume pop-up stays hidden; Mochi changes the volume instead.
    /// Up and down repeat while held.
    VolumeUp,
    VolumeDown,
    VolumeMute,
    /// Caps Lock was pressed (it still reaches Windows, which toggles it).
    CapsLock,
    /// A digit pressed while Win is held: 1 to 9, and 10 for 0; `shift` when Shift is held too. Kept from Windows,
    /// whose taskbar would otherwise act on it; Win's release is then masked so Start does not open.
    WinNumber {
        number: u8,
        shift: bool,
    },
    /// Tab pressed while Win is held; kept from Windows, whose Task View would open.
    WinTab,
}

/// What the hook does with the key it was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Swallow,
    /// Swallow this release, then replay the masking key and the release itself.
    MaskedRelease,
}

/// Which shortcuts are taken over or watched; everything else always passes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyPolicy {
    pub catch_win: bool,
    pub catch_alt_tab: bool,
    /// Keep the volume keys from Windows and report them.
    pub take_volume: bool,
    /// Report Caps Lock presses, letting them through.
    pub watch_caps_lock: bool,
    /// Take Win+1 to Win+0 (with or without Shift) from Windows and report them.
    pub win_numbers: bool,
    /// Take Win+Tab from Windows and report it.
    pub win_tab: bool,
}

impl KeyPolicy {
    /// Win taps and Alt+Tab, for the switcher experiments.
    pub const SWITCHING: Self = Self {
        catch_win: true,
        catch_alt_tab: true,
        take_volume: false,
        watch_caps_lock: false,
        win_numbers: false,
        win_tab: false,
    };

    /// What either policy takes or watches.
    pub fn union(self, other: Self) -> Self {
        Self {
            catch_win: self.catch_win || other.catch_win,
            catch_alt_tab: self.catch_alt_tab || other.catch_alt_tab,
            take_volume: self.take_volume || other.take_volume,
            watch_caps_lock: self.watch_caps_lock || other.watch_caps_lock,
            win_numbers: self.win_numbers || other.win_numbers,
            win_tab: self.win_tab || other.win_tab,
        }
    }

    /// Whether this policy asked for `shortcut`.
    pub fn wants(self, shortcut: Shortcut) -> bool {
        match shortcut {
            Shortcut::WinTap => self.catch_win,
            Shortcut::AltTab { .. } | Shortcut::AltTabCommit | Shortcut::AltTabCancel => self.catch_alt_tab,
            Shortcut::VolumeUp | Shortcut::VolumeDown | Shortcut::VolumeMute => self.take_volume,
            Shortcut::CapsLock => self.watch_caps_lock,
            Shortcut::WinNumber { .. } => self.win_numbers,
            Shortcut::WinTab => self.win_tab,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Switcher {
    Idle,
    Active,
    Cancelled,
    /// Given to Windows' own switcher: Tab, Escape and Alt's release pass until Alt is released.
    HandedOver,
}

/// Tracks modifier state across key events. Fed only from the hook thread.
#[derive(Clone, Debug)]
pub struct KeyMachine {
    policy: KeyPolicy,
    win_down: bool,
    win_used: bool,
    /// A key pressed with Win was swallowed, so Windows saw Win alone: its release must be masked.
    win_mask: bool,
    ctrl_down: bool,
    alt_down: bool,
    shift_down: bool,
    /// Caps Lock and Mute are down: their key repeats are not new presses.
    caps_down: bool,
    mute_down: bool,
    switcher: Switcher,
    /// Keys whose press was swallowed, so their release is swallowed as well.
    swallowed: [bool; 256],
}

impl KeyMachine {
    pub fn new(policy: KeyPolicy) -> Self {
        Self {
            policy,
            win_down: false,
            win_used: false,
            win_mask: false,
            ctrl_down: false,
            alt_down: false,
            shift_down: false,
            caps_down: false,
            mute_down: false,
            switcher: Switcher::Idle,
            swallowed: [false; 256],
        }
    }

    /// Changes which shortcuts are taken over, keeping what is known of the keys held down.
    pub fn set_policy(&mut self, policy: KeyPolicy) {
        self.policy = policy;
    }

    /// Whether Win was last seen going down.
    pub fn win_down(&self) -> bool {
        self.win_down
    }

    /// Win is up although its release was never seen: the lock screen (Win+L) and programs running as administrator
    /// keep keys from the hook.
    pub fn win_is_up(&mut self) {
        self.win_down = false;
        self.win_mask = false;
    }

    /// Stops catching the Alt+Tab under way, so Windows' own switcher gets its keys until Alt is released. Does
    /// nothing when no Alt+Tab is under way.
    pub fn hand_over(&mut self) {
        if self.switcher == Switcher::Active {
            self.switcher = Switcher::HandedOver;
        }
    }

    pub fn feed(&mut self, key: KeyInput) -> (Verdict, Option<Shortcut>) {
        let KeyInput { vk: code, down } = key;
        let slot = usize::from(code & 0xFF);
        if !down && code == vk::VOLUME_MUTE {
            self.mute_down = false;
        }
        if !down && self.swallowed[slot] {
            self.swallowed[slot] = false;
            return (Verdict::Swallow, None);
        }
        if down && !matches!(code, vk::LWIN | vk::RWIN) && self.win_down {
            self.win_used = true;
        }

        let result = match code {
            vk::LWIN | vk::RWIN => self.win(down),
            vk::MENU | vk::LMENU | vk::RMENU => self.alt(down),
            vk::SHIFT | vk::LSHIFT | vk::RSHIFT => {
                self.shift_down = down;
                (Verdict::Pass, None)
            }
            vk::CONTROL | vk::LCONTROL | vk::RCONTROL => {
                self.ctrl_down = down;
                (Verdict::Pass, None)
            }
            vk::DIGIT_0..=vk::DIGIT_9
                if down && self.win_down && !self.alt_down && !self.ctrl_down && self.policy.win_numbers =>
            {
                self.win_mask = true;
                let number = if code == vk::DIGIT_0 { 10 } else { (code - vk::DIGIT_0) as u8 };
                (Verdict::Swallow, Some(Shortcut::WinNumber { number, shift: self.shift_down }))
            }
            vk::TAB if down && self.win_down && !self.alt_down && !self.ctrl_down && self.policy.win_tab => {
                self.win_mask = true;
                // Held down, Tab repeats; that is still one press.
                (Verdict::Swallow, (!self.swallowed[slot]).then_some(Shortcut::WinTab))
            }
            vk::TAB
                if down
                    && self.alt_down
                    && !self.win_down
                    && self.policy.catch_alt_tab
                    && self.switcher != Switcher::HandedOver =>
            {
                self.switcher = Switcher::Active;
                (Verdict::Swallow, Some(Shortcut::AltTab { reverse: self.shift_down, sticky: self.ctrl_down }))
            }
            vk::ESCAPE if down && self.switcher == Switcher::Active => {
                self.switcher = Switcher::Cancelled;
                (Verdict::Swallow, Some(Shortcut::AltTabCancel))
            }
            vk::VOLUME_UP if down && self.policy.take_volume => (Verdict::Swallow, Some(Shortcut::VolumeUp)),
            vk::VOLUME_DOWN if down && self.policy.take_volume => (Verdict::Swallow, Some(Shortcut::VolumeDown)),
            vk::VOLUME_MUTE if down && self.policy.take_volume => {
                let pressed = !self.mute_down;
                self.mute_down = true;
                (Verdict::Swallow, pressed.then_some(Shortcut::VolumeMute))
            }
            vk::CAPITAL if self.policy.watch_caps_lock => {
                let pressed = down && !self.caps_down;
                self.caps_down = down;
                (Verdict::Pass, pressed.then_some(Shortcut::CapsLock))
            }
            _ => (Verdict::Pass, None),
        };
        if down && result.0 == Verdict::Swallow {
            self.swallowed[slot] = true;
        }
        result
    }

    fn win(&mut self, down: bool) -> (Verdict, Option<Shortcut>) {
        if down {
            if !self.win_down {
                self.win_down = true;
                self.win_used = false;
            }
            return (Verdict::Pass, None);
        }
        let tapped = self.win_down && !self.win_used;
        let masked = std::mem::take(&mut self.win_mask);
        self.win_down = false;
        if tapped && self.policy.catch_win {
            (Verdict::MaskedRelease, Some(Shortcut::WinTap))
        } else if masked {
            (Verdict::MaskedRelease, None)
        } else {
            (Verdict::Pass, None)
        }
    }

    fn alt(&mut self, down: bool) -> (Verdict, Option<Shortcut>) {
        self.alt_down = down;
        if down {
            return (Verdict::Pass, None);
        }
        let switcher = std::mem::replace(&mut self.switcher, Switcher::Idle);
        match switcher {
            Switcher::Idle | Switcher::HandedOver => (Verdict::Pass, None),
            Switcher::Active => (Verdict::MaskedRelease, Some(Shortcut::AltTabCommit)),
            Switcher::Cancelled => (Verdict::MaskedRelease, None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(machine: &mut KeyMachine, keys: &[KeyInput]) -> Vec<(Verdict, Option<Shortcut>)> {
        keys.iter().map(|&key| machine.feed(key)).collect()
    }

    use KeyInput as K;
    use Verdict::{MaskedRelease, Pass, Swallow};

    #[test]
    fn win_tapped_alone_is_caught_and_masked() {
        let mut m = KeyMachine::new(KeyPolicy::SWITCHING);
        let out = run(&mut m, &[K::down(vk::LWIN), K::down(vk::LWIN), K::up(vk::LWIN)]);
        assert_eq!(out, [(Pass, None), (Pass, None), (MaskedRelease, Some(Shortcut::WinTap))]);
    }

    #[test]
    fn win_shortcuts_reach_windows_untouched() {
        let mut m = KeyMachine::new(KeyPolicy::SWITCHING);
        let e = 0x45;
        let out = run(&mut m, &[K::down(vk::RWIN), K::down(e), K::up(e), K::up(vk::RWIN)]);
        assert!(out.iter().all(|&o| o == (Pass, None)), "{out:?}");
        // The next lone tap is still caught.
        assert_eq!(run(&mut m, &[K::down(vk::LWIN), K::up(vk::LWIN)])[1].1, Some(Shortcut::WinTap));
    }

    #[test]
    fn alt_tab_cycles_and_commits_on_alt_release() {
        let mut m = KeyMachine::new(KeyPolicy::SWITCHING);
        let out = run(
            &mut m,
            &[
                K::down(vk::LMENU),
                K::down(vk::TAB),
                K::up(vk::TAB),
                K::down(vk::LSHIFT),
                K::down(vk::TAB),
                K::down(vk::TAB),
                K::up(vk::TAB),
                K::up(vk::LSHIFT),
                K::up(vk::LMENU),
            ],
        );
        assert_eq!(
            out,
            [
                (Pass, None),
                (Swallow, Some(Shortcut::AltTab { reverse: false, sticky: false })),
                (Swallow, None),
                (Pass, None),
                (Swallow, Some(Shortcut::AltTab { reverse: true, sticky: false })),
                (Swallow, Some(Shortcut::AltTab { reverse: true, sticky: false })),
                (Swallow, None),
                (Pass, None),
                (MaskedRelease, Some(Shortcut::AltTabCommit)),
            ]
        );
    }

    #[test]
    fn escape_cancels_alt_tab_and_alt_release_stays_masked() {
        let mut m = KeyMachine::new(KeyPolicy::SWITCHING);
        let out = run(
            &mut m,
            &[
                K::down(vk::MENU),
                K::down(vk::TAB),
                K::up(vk::TAB),
                K::down(vk::ESCAPE),
                K::up(vk::ESCAPE),
                K::up(vk::MENU),
            ],
        );
        assert_eq!(out[3], (Swallow, Some(Shortcut::AltTabCancel)));
        assert_eq!(out[4], (Swallow, None));
        assert_eq!(out[5], (MaskedRelease, None));
    }

    #[test]
    fn ctrl_alt_tab_is_sticky() {
        let mut m = KeyMachine::new(KeyPolicy::SWITCHING);
        let out = run(&mut m, &[K::down(vk::LCONTROL), K::down(vk::LMENU), K::down(vk::TAB)]);
        assert_eq!(out[2], (Swallow, Some(Shortcut::AltTab { reverse: false, sticky: true })));
    }

    #[test]
    fn handed_over_alt_tab_reaches_windows_until_alt_is_released() {
        let mut m = KeyMachine::new(KeyPolicy::SWITCHING);
        let out = run(&mut m, &[K::down(vk::LMENU), K::down(vk::TAB)]);
        assert_eq!(out[1], (Swallow, Some(Shortcut::AltTab { reverse: false, sticky: false })));
        m.hand_over();
        let out = run(
            &mut m,
            &[
                // The Tab whose press Mochi took: its release stays Mochi's.
                K::up(vk::TAB),
                K::down(vk::TAB),
                K::up(vk::TAB),
                K::down(vk::ESCAPE),
                K::up(vk::ESCAPE),
                K::up(vk::LMENU),
            ],
        );
        assert_eq!(out, [(Swallow, None), (Pass, None), (Pass, None), (Pass, None), (Pass, None), (Pass, None)]);
        // The next Alt+Tab is caught again; handing over with none under way changes nothing.
        m.hand_over();
        let out = run(&mut m, &[K::down(vk::LMENU), K::down(vk::TAB), K::up(vk::TAB), K::up(vk::LMENU)]);
        assert_eq!(out[1].1, Some(Shortcut::AltTab { reverse: false, sticky: false }));
        assert_eq!(out[3], (MaskedRelease, Some(Shortcut::AltTabCommit)));
    }

    #[test]
    fn plain_alt_and_escape_pass() {
        let mut m = KeyMachine::new(KeyPolicy::SWITCHING);
        let out = run(&mut m, &[K::down(vk::LMENU), K::up(vk::LMENU), K::down(vk::ESCAPE), K::up(vk::ESCAPE)]);
        assert!(out.iter().all(|&o| o == (Pass, None)), "{out:?}");
    }

    #[test]
    fn tab_released_after_alt_is_still_swallowed() {
        let mut m = KeyMachine::new(KeyPolicy::SWITCHING);
        let out = run(&mut m, &[K::down(vk::LMENU), K::down(vk::TAB), K::up(vk::LMENU), K::up(vk::TAB)]);
        assert_eq!(out[2], (MaskedRelease, Some(Shortcut::AltTabCommit)));
        assert_eq!(out[3], (Swallow, None));
    }

    #[test]
    fn switched_off_shortcuts_pass() {
        let mut m = KeyMachine::new(KeyPolicy::default());
        let out = run(
            &mut m,
            &[
                K::down(vk::LWIN),
                K::up(vk::LWIN),
                K::down(vk::LMENU),
                K::down(vk::TAB),
                K::up(vk::TAB),
                K::up(vk::LMENU),
            ],
        );
        assert!(out.iter().all(|&o| o == (Pass, None)), "{out:?}");
    }

    #[test]
    fn volume_keys_are_kept_from_windows_and_caps_lock_is_watched() {
        let policy = KeyPolicy { take_volume: true, watch_caps_lock: true, ..KeyPolicy::default() };
        let mut m = KeyMachine::new(policy);
        let out = run(
            &mut m,
            &[
                K::down(vk::VOLUME_UP),
                K::down(vk::VOLUME_UP),
                K::up(vk::VOLUME_UP),
                K::down(vk::VOLUME_MUTE),
                K::down(vk::VOLUME_MUTE),
                K::up(vk::VOLUME_MUTE),
                K::down(vk::VOLUME_MUTE),
                K::up(vk::VOLUME_MUTE),
                K::down(vk::CAPITAL),
                K::down(vk::CAPITAL),
                K::up(vk::CAPITAL),
            ],
        );
        assert_eq!(
            out,
            [
                (Swallow, Some(Shortcut::VolumeUp)),
                (Swallow, Some(Shortcut::VolumeUp)),
                (Swallow, None),
                (Swallow, Some(Shortcut::VolumeMute)),
                (Swallow, None),
                (Swallow, None),
                (Swallow, Some(Shortcut::VolumeMute)),
                (Swallow, None),
                (Pass, Some(Shortcut::CapsLock)),
                (Pass, None),
                (Pass, None),
            ]
        );
        // Without the policy they are ordinary keys.
        let mut plain = KeyMachine::new(KeyPolicy::SWITCHING);
        let out = run(&mut plain, &[K::down(vk::VOLUME_DOWN), K::up(vk::VOLUME_DOWN), K::down(vk::CAPITAL)]);
        assert!(out.iter().all(|&o| o == (Pass, None)), "{out:?}");
    }

    #[test]
    fn a_win_release_missed_on_the_lock_screen_does_not_cost_the_next_tap() {
        let mut m = KeyMachine::new(KeyPolicy { win_numbers: true, ..KeyPolicy::SWITCHING });
        // Win+L: the lock screen gets both releases.
        run(&mut m, &[K::down(vk::LWIN), K::down(0x4C)]);
        assert!(m.win_down());
        m.win_is_up();
        assert_eq!(m.feed(K::down(vk::DIGIT_0)), (Pass, None), "a digit typed now is not Win+0");
        let out = run(&mut m, &[K::up(vk::DIGIT_0), K::down(vk::LWIN), K::up(vk::LWIN)]);
        assert_eq!(out[2], (MaskedRelease, Some(Shortcut::WinTap)));
    }

    #[test]
    fn one_machine_serves_every_policy() {
        let numbers = KeyPolicy { win_numbers: true, ..KeyPolicy::default() };
        let win = KeyPolicy { catch_win: true, ..KeyPolicy::default() };
        let mut m = KeyMachine::new(numbers.union(win));
        let one = vk::DIGIT_0 + 1;
        // Win+1 is the taskbar's and never also a tap of Win.
        let out = run(&mut m, &[K::down(vk::LWIN), K::down(one), K::up(one), K::up(vk::LWIN)]);
        assert_eq!(out[1].1, Some(Shortcut::WinNumber { number: 1, shift: false }));
        assert_eq!(out[3], (MaskedRelease, None));
        // After a tap, digits are typed again.
        let out = run(&mut m, &[K::down(vk::LWIN), K::up(vk::LWIN), K::down(one), K::up(one)]);
        assert_eq!(out[1], (MaskedRelease, Some(Shortcut::WinTap)));
        assert_eq!(out[2..], [(Pass, None), (Pass, None)]);
        assert!(win.wants(Shortcut::WinTap) && !numbers.wants(Shortcut::WinTap));
        // Dropping a policy in the middle of a press leaves the key to Windows.
        m.feed(K::down(vk::LWIN));
        m.set_policy(numbers);
        assert_eq!(m.feed(K::up(vk::LWIN)), (Pass, None));
    }

    #[test]
    fn win_tab_is_taken_once_per_press() {
        let mut m = KeyMachine::new(KeyPolicy { win_tab: true, ..KeyPolicy::SWITCHING });
        let win_tab = [K::down(vk::LWIN), K::down(vk::TAB), K::down(vk::TAB), K::up(vk::TAB), K::up(vk::LWIN)];
        let out = run(&mut m, &win_tab);
        assert_eq!(out[1..3], [(Swallow, Some(Shortcut::WinTab)), (Swallow, None)]);
        assert_eq!(out[3..], [(Swallow, None), (MaskedRelease, None)], "Start stays shut, and it is no tap");
        // Alt+Tab is still Flip's, and without the policy Win+Tab is Windows'.
        assert!(matches!(run(&mut m, &[K::down(vk::LMENU), K::down(vk::TAB)])[1].1, Some(Shortcut::AltTab { .. })));
        let mut plain = KeyMachine::new(KeyPolicy::SWITCHING);
        assert!(run(&mut plain, &win_tab).iter().all(|o| *o == (Pass, None)));
    }

    #[test]
    fn win_release_without_press_passes() {
        let mut m = KeyMachine::new(KeyPolicy::SWITCHING);
        assert_eq!(m.feed(K::up(vk::LWIN)), (Pass, None));
    }

    #[test]
    fn win_numbers_are_taken_and_start_stays_shut() {
        let mut m = KeyMachine::new(KeyPolicy { win_numbers: true, ..KeyPolicy::default() });
        let three = vk::DIGIT_0 + 3;
        let out = run(
            &mut m,
            &[
                K::down(vk::LWIN),
                K::down(three),
                K::up(three),
                K::down(vk::LSHIFT),
                K::down(vk::DIGIT_0),
                K::up(vk::DIGIT_0),
                K::up(vk::LSHIFT),
                K::up(vk::LWIN),
            ],
        );
        assert_eq!(
            out,
            [
                (Pass, None),
                (Swallow, Some(Shortcut::WinNumber { number: 3, shift: false })),
                (Swallow, None),
                (Pass, None),
                (Swallow, Some(Shortcut::WinNumber { number: 10, shift: true })),
                (Swallow, None),
                (Pass, None),
                (MaskedRelease, None),
            ]
        );
        // Digits without Win, and Win+Ctrl+digit (Windows' own), pass; so does the next Win release.
        let out = run(
            &mut m,
            &[K::down(three), K::up(three), K::down(vk::LWIN), K::down(vk::LCONTROL), K::down(three), K::up(three)],
        );
        assert!(out.iter().all(|&o| o == (Pass, None)), "{out:?}");
        assert_eq!(run(&mut m, &[K::up(vk::LCONTROL), K::up(vk::LWIN)]), [(Pass, None), (Pass, None)]);
        // Without the policy Win+digit is Windows'.
        let mut plain = KeyMachine::new(KeyPolicy::SWITCHING);
        let out = run(&mut plain, &[K::down(vk::LWIN), K::down(three), K::up(three), K::up(vk::LWIN)]);
        assert!(out.iter().all(|&o| o == (Pass, None)), "{out:?}");
    }
}
