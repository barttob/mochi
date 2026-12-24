//! Tally, an example Mod: counts something towards a goal and keeps the count in its data folder.
//!
//! Shows a closed look, an open one with a button and a slider, clicks and the wheel on the pill, a card for the home
//! tab, and keeping what matters. It reads JSON with Mochi's own small reader; any JSON library does.

use std::io::{BufRead, Write};
use std::path::PathBuf;

use mochi_core::json::{self, Json, string};

/// The most the slider goes to.
const MOST: f64 = 20.0;

struct Tally {
    file: PathBuf,
    /// What it counts.
    what: String,
    count: u32,
    goal: u32,
}

impl Tally {
    fn load(folder: &str, what: &str) -> Self {
        let file = PathBuf::from(folder).join("tally.txt");
        let kept = std::fs::read_to_string(&file).unwrap_or_default();
        let mut numbers = kept.split_whitespace().map(|number| number.parse().ok());
        let mut next = |usual| numbers.next().flatten().unwrap_or(usual);
        Self { count: next(0), goal: next(8).max(1), file, what: what.into() }
    }

    /// Keeps the numbers at once, since a Mod can be stopped at any time.
    fn save(&self) {
        if let Err(error) = std::fs::write(&self.file, format!("{} {}", self.count, self.goal)) {
            // Standard error is the Mod's log.
            eprintln!("cannot save: {error}");
        }
    }

    fn look(&self) -> String {
        let count = format!("{}/{}", self.count, self.goal);
        let done = (self.count as f32 / self.goal as f32).min(1.0);
        let tone = if self.count >= self.goal { "accent" } else { "normal" };
        let left = match self.goal.saturating_sub(self.count) {
            0 => "Done for today".to_string(),
            left => format!("{left} to go"),
        };
        format!(
            r#"{{"type":"look",
            "closed":{{"type":"row","children":[{{"type":"icon","icon":"E9D5","tone":"{tone}"}},"{count}"]}},
            "tooltip":{tip},
            "tile":{{"icon":"E9D5","title":{what},"note":"{count}","line":"{left}"}},
            "open":{{"type":"column","children":[
                {{"type":"text","text":{what},"heading":true,"size":"subtitle"}},
                {{"type":"row","children":[{{"type":"text","text":"{count}","bold":true}},{{"type":"text","text":"{left}","tone":"muted"}}]}},
                {{"type":"progress","value":{done},"width":240}},
                {{"type":"row","children":[
                    {{"type":"button","id":"more","content":"One more","filled":true}},
                    {{"type":"button","id":"less","content":"One less"}},
                    {{"type":"button","id":"reset","content":"Start over"}}]}},
                {{"type":"text","text":"Goal: {goal}","tone":"muted"}},
                {{"type":"slider","id":"goal","value":{slider},"width":200,"label":"Goal"}}]}}}}"#,
            tip = string(&format!("{} {}, {left}", count, self.what)),
            what = string(&self.what),
            goal = self.goal,
            slider = f64::from(self.goal) / MOST,
        )
        // A message is one line.
        .replace('\n', "")
    }

    /// Takes in a message; true when there is something new to show.
    fn hear(&mut self, message: &Json) -> bool {
        let of = |key: &str| message.get(key).and_then(Json::as_str).unwrap_or_default();
        match of("type") {
            "press" => match of("id") {
                "more" => self.count += 1,
                "less" => self.count = self.count.saturating_sub(1),
                _ => self.count = 0,
            },
            "wheel" => match message.get("steps").and_then(Json::as_f64) {
                Some(steps) if steps > 0.0 => self.count += 1,
                _ => self.count = self.count.saturating_sub(1),
            },
            "click" if of("button") == "middle" => self.count += 1,
            "set" => {
                let value = message.get("value").and_then(Json::as_f64).unwrap_or_default();
                self.goal = ((value * MOST).round() as u32).max(1);
            }
            // Later versions of Mochi may send more.
            _ => return false,
        }
        self.save();
        true
    }
}

fn say(message: &str) {
    let mut out = std::io::stdout().lock();
    // Fails once Mochi has gone, and with it the reason to run.
    if writeln!(out, "{message}").and_then(|()| out.flush()).is_err() {
        std::process::exit(0);
    }
}

fn main() {
    let mut tally = None;
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Some(message) = json::parse(&line) else { continue };
        let of = |key: &str| message.get(key).and_then(Json::as_str);
        match (of("type"), &mut tally) {
            (Some("hello"), _) => {
                let what = message.get("options").and_then(|options| options.get("what")).and_then(Json::as_str);
                let new = Tally::load(of("data").unwrap_or("."), what.unwrap_or("Tally"));
                say(r#"{"type":"ready","protocol":1}"#);
                say(&new.look());
                tally = Some(new);
            }
            (Some("ping"), _) => {
                let n = message.get("n").and_then(Json::as_f64).unwrap_or_default();
                say(&format!(r#"{{"type":"pong","n":{n}}}"#));
            }
            (Some("stop"), _) => return,
            (Some("error"), _) => eprintln!("Mochi said: {}", of("message").unwrap_or_default()),
            (_, Some(tally)) => {
                if tally.hear(&message) {
                    say(&tally.look());
                }
            }
            _ => {}
        }
    }
}
