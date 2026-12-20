//! The AI Bit shows Codex and Claude Code subscription usage, not API billing.

mod config;
mod logic;
mod view;

use mochi_core::events::{AiUsage, Event, Need, Subscription, UsageWindow};
use mochi_ui::Node;

use crate::bit::{Bit, BitContext, Kind};
use crate::options::{OptionError, Options};
use config::Period;
use logic::Shown;

pub const KIND: Kind = Kind {
    name: "ai",
    summary: "Codex and Claude Code subscription usage and resets",
    create,
    sample: || {
        let window = |percent, minutes: i64| Some(UsageWindow { percent, resets_at: minutes * 60 });
        vec![Event::Ai(AiUsage {
            codex: Subscription { five_hour: window(34, 132), weekly: window(68, 3240) },
            claude: Subscription { five_hour: window(92, 48), weekly: window(41, 6300) },
            now: 0,
            claude_status_line: mochi_core::events::ClaudeStatusLine::Shared,
            claude_online: true,
            claude_connection: mochi_core::events::AiConnection::SignedIn,
            ..Default::default()
        })]
    },
};

fn create(options: &Options, _ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    Ok(Box::new(Ai { period: config::read(options)?, shown: Default::default() }))
}

struct Ai {
    period: Period,
    shown: [Shown; 2],
}

impl Bit for Ai {
    fn title(&self) -> String {
        "AI usage".into()
    }

    fn needs(&self) -> Vec<Need> {
        vec![Need::Ai]
    }

    fn update(&mut self, event: &Event) -> bool {
        let Event::Ai(state) = event else { return false };
        let shown = [
            Shown { online: state.codex_online, ..Shown::new(state.codex, state.codex_connection, state.now) },
            Shown {
                status_line: state.claude_status_line,
                online: state.claude_online,
                ..Shown::new(state.claude, state.claude_connection, state.now)
            },
        ];
        if self.shown == shown {
            return false;
        }
        self.shown = shown;
        true
    }

    fn closed(&self) -> Node {
        view::closed(self.shown, self.period)
    }

    fn open(&self) -> Option<Node> {
        Some(view::open(self.shown))
    }

    fn tooltip(&self) -> Option<String> {
        let period = match self.period {
            Period::FiveHour => "5-hour",
            Period::Weekly => "weekly",
        };
        Some(format!("Codex and Claude Code · {period} usage"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_buttons_follow_sign_in_even_without_a_usage_reading() {
        use mochi_core::command::Action;
        use mochi_core::events::AiConnection;
        let mut bit = Ai { period: Period::FiveHour, shown: Default::default() };
        let open = bit.open().unwrap();
        for command in ["ai.codex.login", "ai.codex.connect", "ai.claude.login", "ai.claude.setup", "ai.claude.connect"]
        {
            assert!(open.actions().contains(&Action::command(command)));
        }
        assert!(bit.update(&Event::Ai(AiUsage {
            codex_connection: AiConnection::RefreshFailed,
            codex_online: true,
            claude_connection: AiConnection::SigningIn,
            ..Default::default()
        })));
        let open = bit.open().unwrap();
        assert_eq!(open.actions(), [Action::command("ai.codex.disconnect")]);
        assert!(open.texts().contains(&"Finish signing in in your browser…"));
        assert!(bit.update(&Event::Ai(AiUsage {
            claude_status_line: mochi_core::events::ClaudeStatusLine::Custom,
            ..Default::default()
        })));
        assert!(bit.open().unwrap().actions().contains(&Action::command("ai.claude.setup")));
        assert!(bit.update(&(KIND.sample)()[0]));
        let open = bit.open().unwrap();
        assert!(open.actions().contains(&Action::command("ai.claude.remove")));
        assert!(open.actions().contains(&Action::command("ai.claude.disconnect")));
        assert!(!open.actions().contains(&Action::command("ai.claude.connect")));
        assert!(open.texts().contains(&"Connected · checks every 5 minutes"));
        assert!(!open.actions().contains(&Action::command("ai.claude.setup")));
    }

    #[test]
    fn weekly_bar_keeps_both_windows_in_details() {
        let locale = mochi_core::time::LocaleNames::english();
        let ctx = BitContext { id: "ai", locale: &locale };
        let mut bit = create(&toml::from_str("period = 'week'").unwrap(), &ctx).unwrap();
        assert_eq!(bit.closed().texts(), ["Codex —", "Claude —"]);
        let sample = (KIND.sample)();
        assert!(bit.update(&sample[0]));
        assert!(!bit.update(&sample[0]));
        assert_eq!(bit.closed().texts(), ["Codex 68%", "Claude 41%"]);
        let open = bit.open().unwrap();
        for text in ["34%", "92%", "Resets in 2h 12m", "Resets in 4d 9h"] {
            assert!(open.texts().contains(&text));
        }
        assert!(create(&toml::from_str("period = 'day'").unwrap(), &ctx).is_err());
    }
}
