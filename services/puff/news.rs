//! What Puff says about a change: each tracker keeps the last state seen and turns a new one into `PuffNews`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use mochi_core::events::{AudioDevice, AudioState, BluetoothState, PowerState, PuffKind, PuffNews};
use mochi_windows::volume::Volume;

/// Battery levels, in percent, warned about once each per discharge, highest first.
const LOW: [u8; 3] = [20, 10, 5];

fn news(kind: PuffKind, level: Option<f32>, off: bool, text: impl Into<String>) -> PuffNews {
    PuffNews { kind, level, off, text: text.into() }
}

fn percent(level: f32) -> u8 {
    (level.clamp(0.0, 1.0) * 100.0).round() as u8
}

/// The speakers' volume, to the percent, mute and default device.
pub(crate) struct VolumeNews {
    last: Option<(u8, bool, String)>,
}

impl VolumeNews {
    /// `start` is the volume at start (None when it could not be read); it is never news.
    pub(crate) fn new(start: Option<&Volume>) -> Self {
        Self { last: start.map(Self::seen) }
    }

    fn seen(volume: &Volume) -> (u8, bool, String) {
        (percent(volume.level), volume.muted, volume.device.clone())
    }

    /// News when the volume differs from the last one seen, or always after a volume key (`key`), even one that
    /// could not move the level, as Windows does.
    pub(crate) fn update(&mut self, now: &Volume, key: bool) -> Option<PuffNews> {
        let seen = Self::seen(now);
        if !key && self.last.as_ref() == Some(&seen) {
            return None;
        }
        self.last = Some(seen);
        Some(news(PuffKind::Volume, Some(now.level.clamp(0.0, 1.0)), now.muted, now.device.clone()))
    }
}

/// The microphone's mute switch.
pub(crate) struct MicNews {
    muted: Option<bool>,
}

impl MicNews {
    pub(crate) fn new(start: Option<&Volume>) -> Self {
        Self { muted: start.map(|volume| volume.muted) }
    }

    /// News only when mute changed; level changes are not shown.
    pub(crate) fn update(&mut self, now: &Volume) -> Option<PuffNews> {
        if self.muted.replace(now.muted) == Some(now.muted) {
            return None;
        }
        let text = if now.muted { "Microphone off" } else { "Microphone on" };
        Some(news(PuffKind::Microphone, None, now.muted, text))
    }
}

/// The built-in screen's brightness. The first reading is the state at start.
#[derive(Default)]
pub(crate) struct BrightnessNews {
    last: Option<u8>,
}

impl BrightnessNews {
    pub(crate) fn update(&mut self, percent: u8) -> Option<PuffNews> {
        let before = self.last.replace(percent);
        if before.is_none_or(|before| before == percent) {
            return None;
        }
        Some(news(PuffKind::Brightness, Some(f32::from(percent.min(100)) / 100.0), false, "Brightness"))
    }
}

/// The Caps Lock light.
pub(crate) struct CapsNews {
    on: bool,
}

impl CapsNews {
    pub(crate) fn new(on: bool) -> Self {
        Self { on }
    }

    pub(crate) fn update(&mut self, on: bool) -> Option<PuffNews> {
        if std::mem::replace(&mut self.on, on) == on {
            return None;
        }
        Some(news(PuffKind::CapsLock, None, !on, if on { "Caps Lock on" } else { "Caps Lock off" }))
    }
}

/// The power source, battery saver and low battery, on machines with a battery.
pub(crate) struct BatteryNews {
    last: PowerState,
    /// How many of `LOW` were passed in this discharge (all of them count as passed while plugged in).
    warned: usize,
}

impl BatteryNews {
    pub(crate) fn new(start: PowerState) -> Self {
        Self { warned: passed(&start), last: start }
    }

    /// One piece of news at most: the power source first, then a low battery, then battery saver.
    pub(crate) fn update(&mut self, now: PowerState) -> Option<PuffNews> {
        let before = std::mem::replace(&mut self.last, now);
        let percent = now.battery_percent?;
        let level = Some(f32::from(percent) / 100.0);
        let low = passed(&now);
        if now.on_battery != before.on_battery {
            // Levels already passed when unplugging are shown by this news, not warned about again.
            self.warned = low;
            let text = if now.on_battery { "On battery" } else { "Charging" };
            return Some(news(PuffKind::Battery, level, now.on_battery, text));
        }
        if low > self.warned {
            self.warned = low;
            return Some(news(PuffKind::Battery, level, true, "Battery low"));
        }
        if now.saver != before.saver {
            let text = if now.saver { "Battery saver on" } else { "Battery saver off" };
            return Some(news(PuffKind::Battery, level, now.on_battery, text));
        }
        None
    }
}

/// How many of the `LOW` levels a discharge has passed at this state.
fn passed(state: &PowerState) -> usize {
    match state.battery_percent {
        Some(percent) if state.on_battery => LOW.iter().filter(|&&low| percent <= low).count(),
        _ => LOW.len(),
    }
}

/// Drives coming and going, by letter, with the names they had while connected.
#[derive(Default)]
pub(crate) struct DriveNews {
    names: HashMap<char, String>,
}

impl DriveNews {
    /// News for each drive in `letters` (bit 0 for A:); `name` reads a connected drive's name.
    pub(crate) fn update(&mut self, arrived: bool, letters: u32, name: impl Fn(char) -> String) -> Vec<PuffNews> {
        (b'A'..=b'Z')
            .zip(0..)
            .filter(|&(_, bit)| letters & (1 << bit) != 0)
            .map(|(letter, _)| {
                let letter = char::from(letter);
                if arrived {
                    let name = name(letter);
                    let text = format!("{name} connected");
                    self.names.insert(letter, name);
                    news(PuffKind::Devices, None, false, text)
                } else {
                    let name = self.names.remove(&letter).unwrap_or_else(|| format!("Drive ({letter}:)"));
                    news(PuffKind::Devices, None, true, format!("{name} removed"))
                }
            })
            .collect()
    }
}

/// Audio outputs coming and going, by id; a new default alone is not news.
pub(crate) struct OutputNews {
    devices: Vec<AudioDevice>,
}

impl OutputNews {
    pub(crate) fn new(start: Option<AudioState>) -> Self {
        Self { devices: start.map(|state| state.devices).unwrap_or_default() }
    }

    pub(crate) fn update(&mut self, now: AudioState) -> Vec<PuffNews> {
        let before = std::mem::replace(&mut self.devices, now.devices);
        let known = |list: &[AudioDevice], id: &str| list.iter().any(|device| device.id == id);
        let gone = before
            .iter()
            .filter(|old| !known(&self.devices, &old.id))
            .map(|old| news(PuffKind::Devices, None, true, format!("{} disconnected", old.name)));
        let came = self
            .devices
            .iter()
            .filter(|new| !known(&before, &new.id))
            .map(|new| news(PuffKind::Devices, None, false, format!("{} connected", new.name)));
        gone.chain(came).collect()
    }
}

/// How long after an output connects its battery level is still part of that news.
const BATTERY_WAIT: Duration = Duration::from_secs(15);

/// Adds the battery of Bluetooth headphones to the news that they connected, at once or as soon as they report it.
#[derive(Default)]
pub(crate) struct HeadphoneBattery {
    /// Paired devices that report a level: name and percent.
    levels: Vec<(String, u8)>,
    /// News sent without a level, and when.
    waiting: Option<(PuffNews, Instant)>,
}

impl HeadphoneBattery {
    /// Windows names an output after its device, as in `Headphones (WH-1000XM4)`.
    fn level(&self, text: &str) -> Option<f32> {
        let device = self.levels.iter().find(|(name, _)| !name.is_empty() && text.contains(name.as_str()));
        device.map(|(_, percent)| f32::from((*percent).min(100)) / 100.0)
    }

    /// News of an output coming or going, with the level if it came and is known.
    pub(crate) fn add(&mut self, mut news: PuffNews, now: Instant) -> PuffNews {
        self.waiting = None;
        if !news.off {
            news.level = self.level(&news.text);
            if news.level.is_none() {
                self.waiting = Some((news.clone(), now));
            }
        }
        news
    }

    /// The last news again, now with its level, when that has just become known.
    pub(crate) fn update(&mut self, state: BluetoothState, now: Instant) -> Option<PuffNews> {
        self.levels = state.devices.into_iter().filter_map(|d| Some((d.name, d.battery?))).collect();
        let (news, since) = self.waiting.as_ref()?;
        if now.duration_since(*since) > BATTERY_WAIT {
            self.waiting = None;
            return None;
        }
        let level = self.level(&news.text)?;
        self.waiting.take().map(|(news, _)| PuffNews { level: Some(level), ..news })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn volume(level: f32, muted: bool, device: &str) -> Volume {
        Volume { level, muted, device: device.into() }
    }

    fn texts(news: &[PuffNews]) -> Vec<&str> {
        news.iter().map(|news| news.text.as_str()).collect()
    }

    #[test]
    fn volume_reports_changes_to_the_percent_and_not_the_start() {
        let mut track = VolumeNews::new(Some(&volume(0.5, false, "Speakers")));
        assert_eq!(track.update(&volume(0.5, false, "Speakers"), false), None);
        assert_eq!(track.update(&volume(0.501, false, "Speakers"), false), None);
        let news = track.update(&volume(0.52, false, "Speakers"), false).unwrap();
        assert_eq!(news, PuffNews { kind: PuffKind::Volume, level: Some(0.52), off: false, text: "Speakers".into() });
        assert!(track.update(&volume(0.52, true, "Speakers"), false).unwrap().off);
        assert_eq!(track.update(&volume(0.52, true, "Headphones"), false).unwrap().text, "Headphones");
    }

    #[test]
    fn a_volume_key_reports_once_even_at_the_limit() {
        let mut track = VolumeNews::new(Some(&volume(1.0, false, "Speakers")));
        // The key at 100 %: nothing moved, yet the key shows the level.
        assert_eq!(track.update(&volume(1.0, false, "Speakers"), true).unwrap().level, Some(1.0));
        // No endpoint notice follows; if one does, it repeats nothing.
        assert_eq!(track.update(&volume(1.0, false, "Speakers"), false), None);
        // A key that moved the level, then the notice for that move.
        assert!(track.update(&volume(0.98, false, "Speakers"), true).is_some());
        assert_eq!(track.update(&volume(0.98, false, "Speakers"), false), None);
    }

    #[test]
    fn volume_without_a_start_reading_reports_the_first_one() {
        let mut track = VolumeNews::new(None);
        assert!(track.update(&volume(0.3, false, "Speakers"), false).is_some());
        assert_eq!(track.update(&volume(0.3, false, "Speakers"), false), None);
    }

    #[test]
    fn microphone_reports_mute_only() {
        let mut track = MicNews::new(Some(&volume(0.8, false, "Mic")));
        assert_eq!(track.update(&volume(0.4, false, "Mic")), None);
        let off = track.update(&volume(0.4, true, "Mic")).unwrap();
        assert_eq!(off, PuffNews { kind: PuffKind::Microphone, level: None, off: true, text: "Microphone off".into() });
        assert_eq!(track.update(&volume(0.4, true, "Mic")), None);
        assert_eq!(track.update(&volume(0.4, false, "Mic")).unwrap().text, "Microphone on");
    }

    #[test]
    fn brightness_skips_the_first_reading_and_repeats() {
        let mut track = BrightnessNews::default();
        assert_eq!(track.update(60), None);
        assert_eq!(track.update(60), None);
        let news = track.update(70).unwrap();
        assert_eq!(
            news,
            PuffNews { kind: PuffKind::Brightness, level: Some(0.7), off: false, text: "Brightness".into() }
        );
    }

    #[test]
    fn caps_lock_reports_changes_only() {
        let mut track = CapsNews::new(false);
        assert_eq!(track.update(false), None);
        let on = track.update(true).unwrap();
        assert_eq!(on, PuffNews { kind: PuffKind::CapsLock, level: None, off: false, text: "Caps Lock on".into() });
        assert_eq!(track.update(true), None);
        let off = track.update(false).unwrap();
        assert!(off.off);
        assert_eq!(off.text, "Caps Lock off");
    }

    fn power(on_battery: bool, percent: u8, saver: bool) -> PowerState {
        PowerState { on_battery, battery_percent: Some(percent), charging: !on_battery, saver, ..PowerState::default() }
    }

    #[test]
    fn battery_reports_plugging_and_saver() {
        let mut track = BatteryNews::new(power(false, 80, false));
        assert_eq!(track.update(power(false, 81, false)), None);
        let unplugged = track.update(power(true, 81, false)).unwrap();
        assert_eq!(
            unplugged,
            PuffNews { kind: PuffKind::Battery, level: Some(0.81), off: true, text: "On battery".into() }
        );
        assert_eq!(track.update(power(true, 70, true)).unwrap().text, "Battery saver on");
        let plugged = track.update(power(false, 70, true)).unwrap();
        assert_eq!((plugged.text.as_str(), plugged.off), ("Charging", false));
        assert_eq!(track.update(power(false, 70, false)).unwrap().text, "Battery saver off");
    }

    #[test]
    fn battery_low_once_per_level_per_discharge() {
        let mut track = BatteryNews::new(power(true, 30, false));
        let mut said = Vec::new();
        for percent in (0..=29).rev() {
            if let Some(news) = track.update(power(true, percent, false)) {
                said.push((news.text, percent));
            }
        }
        let low = |percent| ("Battery low".to_string(), percent);
        assert_eq!(said, [low(20), low(10), low(5)]);
        // Plugging in ends the discharge; the next one warns again, but not about levels passed when unplugging.
        assert_eq!(track.update(power(false, 15, false)).unwrap().text, "Charging");
        assert_eq!(track.update(power(true, 15, false)).unwrap().text, "On battery");
        assert_eq!(track.update(power(true, 14, false)), None);
        assert_eq!(track.update(power(true, 10, false)).unwrap().text, "Battery low");
        assert_eq!(track.update(power(true, 10, false)), None);
    }

    #[test]
    fn battery_says_nothing_at_start_or_without_a_battery() {
        let mut track = BatteryNews::new(power(true, 8, false));
        assert_eq!(track.update(power(true, 7, false)), None);
        assert_eq!(track.update(power(true, 5, false)).unwrap().text, "Battery low");
        let mains = PowerState::default();
        let mut desktop = BatteryNews::new(mains);
        assert_eq!(desktop.update(PowerState { on_battery: true, ..mains }), None);
        assert_eq!(desktop.update(PowerState { saver: true, ..mains }), None);
    }

    #[test]
    fn drives_keep_their_names_until_removed() {
        let mut track = DriveNews::default();
        let named = |letter| format!("USB DISK ({letter}:)");
        let came = track.update(true, 1 << 4 | 1 << 5, named);
        assert_eq!(texts(&came), ["USB DISK (E:) connected", "USB DISK (F:) connected"]);
        assert!(came.iter().all(|news| news.kind == PuffKind::Devices && !news.off));
        let gone = track.update(false, 1 << 4, |_| unreachable!("a removed drive is not read"));
        assert_eq!(texts(&gone), ["USB DISK (E:) removed"]);
        assert!(gone[0].off);
        // A drive connected before Puff started has no name kept.
        assert_eq!(texts(&track.update(false, 1 << 6, |_| unreachable!())), ["Drive (G:) removed"]);
    }

    #[test]
    fn headphones_connect_with_their_battery_at_once_or_soon_after() {
        use mochi_core::events::{BluetoothDevice, BluetoothKind};
        let paired = |battery| BluetoothState {
            radio: Some(true),
            devices: vec![
                BluetoothDevice {
                    id: "mouse".into(),
                    name: "Mouse".into(),
                    kind: BluetoothKind::Input,
                    connected: true,
                    battery: Some(20),
                },
                BluetoothDevice {
                    id: "buds".into(),
                    name: "Buds 2a".into(),
                    kind: BluetoothKind::Audio,
                    connected: true,
                    battery,
                },
            ],
        };
        let news = |text: &str, off| PuffNews { kind: PuffKind::Devices, level: None, off, text: text.into() };
        let buds = || news("Headphones (Buds 2a) connected", false);
        let start = Instant::now();
        let later = |s| start + Duration::from_secs(s);

        let mut track = HeadphoneBattery::default();
        assert_eq!(track.update(paired(Some(70)), start), None, "a level alone is not news");
        assert_eq!(track.add(buds(), start).level, Some(0.7));
        assert_eq!(track.update(paired(Some(69)), later(1)), None, "said once");
        assert_eq!(track.add(news("Headphones (Buds 2a) disconnected", true), later(2)).level, None);
        assert_eq!(track.add(news("Speakers (Realtek) connected", false), later(3)).level, None);

        track.update(paired(None), later(4));
        assert_eq!(track.add(buds(), later(5)).level, None);
        assert_eq!(track.update(paired(None), later(6)), None);
        let late = track.update(paired(Some(64)), later(8)).unwrap();
        assert_eq!((late.text, late.level), (buds().text, Some(0.64)));

        track.update(paired(None), later(20));
        track.add(buds(), later(20));
        assert_eq!(track.update(paired(Some(60)), later(40)), None, "too late to be about connecting");
        track.update(paired(None), later(50));
        track.add(buds(), later(50));
        track.add(news("Headphones (Buds 2a) disconnected", true), later(51));
        assert_eq!(track.update(paired(Some(60)), later(52)), None, "gone again");
    }

    fn device(id: &str, name: &str) -> AudioDevice {
        AudioDevice { id: id.into(), name: name.into() }
    }

    #[test]
    fn outputs_report_coming_and_going_but_not_a_new_default() {
        let speakers = device("1", "Speakers");
        let headset = device("2", "Headset");
        let mut track = OutputNews::new(Some(AudioState {
            devices: vec![speakers.clone()],
            default: Some("1".into()),
            ..AudioState::default()
        }));
        assert!(
            track
                .update(AudioState { devices: vec![speakers.clone()], default: None, ..AudioState::default() })
                .is_empty()
        );
        let both = vec![speakers.clone(), headset.clone()];
        let came =
            track.update(AudioState { devices: both.clone(), default: Some("2".into()), ..AudioState::default() });
        assert_eq!(texts(&came), ["Headset connected"]);
        assert!(!came[0].off);
        assert!(
            track.update(AudioState { devices: both, default: Some("1".into()), ..AudioState::default() }).is_empty()
        );
        let gone =
            track.update(AudioState { devices: vec![speakers], default: Some("1".into()), ..AudioState::default() });
        assert_eq!(texts(&gone), ["Headset disconnected"]);
        assert!(gone[0].off);
    }
}
