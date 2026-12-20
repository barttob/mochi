//! What the Blob shows: which state it is in, which activities win the room, and the queue of peeks. Pure and
//! tested; times are milliseconds on any clock that only goes forward.

use std::collections::VecDeque;

use mochi_bits::Activity;
use mochi_core::config::BlobStyle;

/// Peeks waiting their turn; a burst beyond this drops the least important.
const QUEUE: usize = 4;

/// The Blob's four states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Nothing is happening: the line, or the Bit picked for rest.
    Rest,
    /// Something runs: up to two activities.
    Live,
    /// Something just happened, for a moment.
    Peek,
    /// Opened: the Bits as tabs.
    Open,
}

/// The state for what is going on. Being open wins over a peek, a peek over activities.
pub fn mode(open: bool, peeking: bool, activities: usize) -> Mode {
    match (open, peeking, activities) {
        (true, ..) => Mode::Open,
        (false, true, _) => Mode::Peek,
        (false, false, 0) => Mode::Rest,
        _ => Mode::Live,
    }
}

/// Whether the Blob is on screen at all. A hidden Blob shows only once revealed (the pointer touched the edge),
/// to peek, or when opened.
pub fn shown(style: BlobStyle, mode: Mode, revealed: bool) -> bool {
    style != BlobStyle::Hidden || revealed || matches!(mode, Mode::Peek | Mode::Open)
}

/// An activity or a peek, with the id of the Bit it came from (None for `blob.peek` text).
#[derive(Clone, Debug, PartialEq)]
pub struct Sourced {
    pub id: Option<String>,
    pub activity: Activity,
}

/// The activities that get the room, best first, at most two. `candidates` come in tab order; ids in `priority`
/// come first, in its order; the rest follow by level, then tab order. Muted ids never show.
pub fn rank(candidates: Vec<Sourced>, priority: &[String], mute: &[String]) -> Vec<Sourced> {
    let listed = |s: &Sourced| s.id.as_ref().and_then(|id| priority.iter().position(|p| p == id));
    let mut kept: Vec<Sourced> =
        candidates.into_iter().filter(|s| s.id.as_ref().is_none_or(|id| !mute.contains(id))).collect();
    // Stable: equal keys keep tab order.
    kept.sort_by_key(|s| (listed(s).unwrap_or(usize::MAX), std::cmp::Reverse(s.activity.level)));
    kept.truncate(2);
    kept
}

/// A Puff has a replacement key but no Bit tab. Script peeks have neither.
#[derive(Debug)]
struct Pending {
    peek: Sourced,
    stay: u64,
    puff: bool,
}

impl Pending {
    fn replaces(&self, older: &Self) -> bool {
        (self.puff && older.puff) || (self.peek.id.is_some() && self.peek.id == older.peek.id)
    }
}

/// The peek on show, until when, and the ones waiting.
#[derive(Debug, Default)]
pub struct Peeks {
    showing: Option<(Pending, u64)>,
    waiting: VecDeque<Pending>,
}

impl Peeks {
    /// Shows `peek` for `stay` ms from `now`, at once if it matters more than the one on show, else after it. A
    /// newer peek from the same source replaces its older one where that stands (a volume that keeps changing
    /// shows once, up to date).
    pub fn push(&mut self, peek: Sourced, now: u64, stay: u64) {
        self.queue(Pending { peek, stay, puff: false }, now);
    }

    pub(crate) fn puff(&mut self, activity: Activity, now: u64, stay: u64) {
        self.queue(Pending { peek: Sourced { id: None, activity }, stay, puff: true }, now);
    }

    fn queue(&mut self, incoming: Pending, now: u64) {
        let until = now + incoming.stay;
        if let Some((current, _)) = &self.showing
            && incoming.replaces(current)
        {
            self.showing = Some((incoming, until));
            return;
        }
        let level = incoming.peek.activity.level;
        let replaces = self.waiting.iter().position(|p| incoming.replaces(p));
        match &self.showing {
            None => self.showing = Some((incoming, until)),
            Some((current, _)) if level > current.peek.activity.level => {
                if let Some(i) = replaces {
                    self.waiting.remove(i);
                }
                self.showing = Some((incoming, until));
            }
            Some(_) => {
                if let Some(i) = replaces {
                    self.waiting[i] = incoming;
                    return;
                }
                if self.waiting.len() == QUEUE {
                    // Drop the least important, the oldest of those first.
                    let (i, least) = self
                        .waiting
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, p)| p.peek.activity.level)
                        .expect("queue is full");
                    if level < least.peek.activity.level {
                        return;
                    }
                    self.waiting.remove(i);
                }
                self.waiting.push_back(incoming);
            }
        }
    }

    pub fn current(&self) -> Option<&Sourced> {
        self.showing.as_ref().map(|(pending, _)| &pending.peek)
    }

    /// When the peek on show ends.
    pub fn deadline(&self) -> Option<u64> {
        self.showing.as_ref().map(|(_, until)| *until)
    }

    /// Ends the peek on show once its time is up and shows the next, the most important first. Returns true when
    /// what shows changed.
    pub fn tick(&mut self, now: u64) -> bool {
        match self.showing {
            Some((_, until)) if until <= now => {
                let best = self.waiting.iter().map(|p| p.peek.activity.level).max();
                let next = best.and_then(|level| self.waiting.iter().position(|p| p.peek.activity.level == level));
                self.showing = next.and_then(|i| self.waiting.remove(i)).map(|p| {
                    let until = now + p.stay;
                    (p, until)
                });
                true
            }
            _ => false,
        }
    }

    /// Forgets every peek: the user opened the Blob and sees for themselves.
    pub fn clear(&mut self) {
        self.showing = None;
        self.waiting.clear();
    }
}

#[cfg(test)]
mod tests {
    use mochi_bits::Level;
    use mochi_ui::Node;

    use super::*;

    fn sourced(id: &str, level: Level) -> Sourced {
        Sourced { id: Some(id.into()), activity: Activity { look: Node::text(id).into(), level } }
    }

    fn ids(list: &[Sourced]) -> Vec<&str> {
        list.iter().map(|s| s.id.as_deref().unwrap_or("-")).collect()
    }

    #[test]
    fn states() {
        assert_eq!(mode(false, false, 0), Mode::Rest);
        assert_eq!(mode(false, false, 2), Mode::Live);
        assert_eq!(mode(false, true, 2), Mode::Peek);
        assert_eq!(mode(true, true, 2), Mode::Open);
        assert!(shown(BlobStyle::Pill, Mode::Rest, false));
        assert!(!shown(BlobStyle::Hidden, Mode::Live, false));
        assert!(shown(BlobStyle::Hidden, Mode::Live, true));
        assert!(shown(BlobStyle::Hidden, Mode::Peek, false));
        assert!(shown(BlobStyle::Hidden, Mode::Open, false));
    }

    #[test]
    fn a_reminder_outranks_a_song() {
        let candidates =
            vec![sourced("media", Level::Ambient), sourced("timer", Level::Running), sourced("reminder", Level::Alert)];
        assert_eq!(ids(&rank(candidates.clone(), &[], &[])), ["reminder", "timer"]);
        assert_eq!(ids(&rank(candidates.clone(), &["media".into()], &[])), ["media", "reminder"], "listed first");
        assert_eq!(ids(&rank(candidates.clone(), &[], &["reminder".into()])), ["timer", "media"], "muted");
        let two = vec![sourced("a", Level::Running), sourced("b", Level::Running)];
        assert_eq!(ids(&rank(two, &[], &[])), ["a", "b"], "ties keep tab order");
    }

    #[test]
    fn peeks_take_turns() {
        let mut peeks = Peeks::default();
        peeks.push(sourced("a", Level::Running), 0, 1000);
        peeks.push(sourced("b", Level::Running), 100, 1000);
        assert_eq!(peeks.current().unwrap().id.as_deref(), Some("a"));
        assert!(!peeks.tick(999));
        assert!(peeks.tick(1000));
        assert_eq!((peeks.current().unwrap().id.as_deref(), peeks.deadline()), (Some("b"), Some(2000)));
        assert!(peeks.tick(2000));
        assert_eq!(peeks.current(), None);
    }

    #[test]
    fn queued_puff_keeps_its_duration_and_has_no_tab() {
        let mut peeks = Peeks::default();
        peeks.push(sourced("puff", Level::Alert), 0, 4000);
        peeks.puff(sourced("quiet", Level::Running).activity, 10, 800);
        peeks.puff(sourced("loud", Level::Running).activity, 50, 900);
        assert!(peeks.tick(4000));
        let current = peeks.current().unwrap();
        assert_eq!(current.id, None);
        assert_eq!(current.activity.look.texts(), ["loud"]);
        assert_eq!(peeks.deadline(), Some(4900));
        assert!(peeks.tick(4900));
        assert!(peeks.current().is_none());
    }

    #[test]
    fn a_newer_peek_from_the_same_source_replaces_the_older() {
        let mut peeks = Peeks::default();
        peeks.push(sourced("puff", Level::Running), 0, 2000);
        peeks.push(sourced("timer", Level::Running), 10, 1000);
        let mut louder = sourced("puff", Level::Running);
        louder.activity.look = Node::text("louder").into();
        peeks.push(louder.clone(), 500, 2000);
        assert_eq!((peeks.current(), peeks.deadline()), (Some(&louder), Some(2500)), "on show: replaced, time renewed");
        peeks.push(sourced("song", Level::Ambient), 600, 1000);
        let mut newer = sourced("song", Level::Ambient);
        newer.activity.look = Node::text("next song").into();
        peeks.push(newer.clone(), 700, 1000);
        assert!(peeks.tick(2500));
        assert_eq!(peeks.current().unwrap().id.as_deref(), Some("timer"));
        assert!(peeks.tick(3500));
        assert_eq!(peeks.current(), Some(&newer), "waiting: replaced in its place, not queued twice");
        assert!(peeks.tick(4500));
        assert_eq!(peeks.current(), None);
    }

    #[test]
    fn an_alert_cuts_in_and_the_least_important_drop() {
        let mut peeks = Peeks::default();
        peeks.push(sourced("song", Level::Ambient), 0, 1000);
        peeks.push(sourced("alert", Level::Alert), 10, 1000);
        assert_eq!(peeks.current().unwrap().id.as_deref(), Some("alert"));
        for (i, level) in [Level::Ambient, Level::Running, Level::Ambient, Level::Running].into_iter().enumerate() {
            peeks.push(sourced(&format!("w{i}"), level), 20, 1000);
        }
        peeks.push(sourced("late", Level::Running), 30, 1000);
        peeks.push(sourced("quiet", Level::Ambient), 30, 1000);
        assert!(peeks.tick(1010));
        assert_eq!(peeks.current().unwrap().id.as_deref(), Some("w1"), "most important waiting first");
        let mut order = Vec::new();
        while peeks.tick(peeks.deadline().unwrap()) && peeks.current().is_some() {
            order.push(peeks.current().unwrap().id.clone().unwrap());
        }
        assert_eq!(order, ["w3", "late", "quiet"], "the oldest of the least important made room");
        peeks.push(sourced("x", Level::Alert), 0, 1000);
        peeks.clear();
        assert_eq!((peeks.current(), peeks.deadline()), (None, None));
    }
}
