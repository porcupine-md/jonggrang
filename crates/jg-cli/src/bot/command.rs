//! What a mention of the bot asks for: `@bot review [code|security|e2e …]`,
//! `@bot pickup`, `@bot stop`, or free text (a question or instruction).
//! Quoted lines (`> …`) and fenced code are skipped, so quoting an old
//! command does not run it again.
use serde::Serialize;

/// A parsed bot command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase", tag = "kind", content = "arg")]
pub enum Command {
    /// Review the pull/merge request in these lanes (as written, lower
    /// case; empty: the configured default). Unknown words are kept so the
    /// reply can name them.
    Review(Vec<String>),
    /// Pick the issue up (also: the issue was assigned to the bot).
    Pickup,
    /// Stop the work on this issue.
    Stop,
    /// Anything else: the text after the mention.
    Ask(String),
}

impl Command {
    /// The `bot:` switch that turns this kind on: `pickup`, `review` or
    /// `relay`.
    pub fn switch(&self) -> &'static str {
        match self {
            Command::Pickup | Command::Stop => "pickup",
            Command::Review(_) => "review",
            Command::Ask(_) => "relay",
        }
    }

    /// One word for logs and replies.
    pub fn name(&self) -> &'static str {
        match self {
            Command::Review(_) => "review",
            Command::Pickup => "pickup",
            Command::Stop => "stop",
            Command::Ask(_) => "question",
        }
    }
}

/// Words after `review` that are not lanes.
const FILLER: &[&str] = &[
    "and", "please", "pls", "this", "the", "it", "pr", "mr", "lane", "lanes", "for", "with", "in",
    "on", "now", "again",
];

/// The command in comment `body` addressed to `@login`; `None` when no
/// live line mentions it.
pub fn parse(body: &str, login: &str) -> Option<Command> {
    let lines = live_lines(body);
    let (at, first_rest) = lines
        .iter()
        .enumerate()
        .find_map(|(i, l)| mention_end(l, login).map(|e| (i, l[e..].to_string())))?;
    // The text after the mention: the rest of that line and the lines after.
    let mut text = first_rest.trim().to_string();
    for l in &lines[at + 1..] {
        text.push('\n');
        text.push_str(l);
    }
    let text = text.trim().to_string();
    let first_line = first_rest.trim();
    let words: Vec<String> = first_line
        .split(|c: char| c.is_whitespace() || c == ',')
        .map(|w| {
            w.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect();
    let first = words.first().map(String::as_str).unwrap_or("");
    let second = words.get(1).map(String::as_str).unwrap_or("");
    Some(match (first, second) {
        ("review", _) => Command::Review(
            words[1..]
                .iter()
                .filter(|w| !FILLER.contains(&w.as_str()))
                .cloned()
                .collect(),
        ),
        ("pickup" | "pick-up", _) | ("pick", "up") => Command::Pickup,
        ("stop", _) => Command::Stop,
        _ => Command::Ask(text),
    })
}

/// Lines outside quotes (`>`) and code fences (```` ``` ````, `~~~`).
fn live_lines(body: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut fence = false;
    for l in body.lines() {
        let t = l.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
            continue;
        }
        if fence || t.starts_with('>') {
            continue;
        }
        out.push(l);
    }
    out
}

/// The byte offset just past the first `@login` in `line` (whole word,
/// any case), outside inline code.
fn mention_end(line: &str, login: &str) -> Option<usize> {
    let at = format!("@{}", login.to_ascii_lowercase());
    let lower = line.to_ascii_lowercase();
    let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    lower.match_indices(&at).find_map(|(i, m)| {
        let before = lower[..i].chars().next_back();
        let after = lower[i + m.len()..].chars().next();
        let ticks = lower[..i].matches('`').count();
        (!before.is_some_and(|c| word(c) || c == '@')
            && !after.is_some_and(word)
            && ticks.is_multiple_of(2))
        .then_some(i + m.len())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(body: &str) -> Option<Command> {
        parse(body, "jonggrang-dev")
    }

    #[test]
    fn commands() {
        assert_eq!(p("@jonggrang-dev review"), Some(Command::Review(vec![])));
        assert_eq!(
            p("@jonggrang-dev review code, security"),
            Some(Command::Review(vec!["code".into(), "security".into()]))
        );
        assert_eq!(
            p("Hey @Jonggrang-Dev: Review this PR for security and e2e please."),
            Some(Command::Review(vec!["security".into(), "e2e".into()]))
        );
        assert_eq!(
            p("@jonggrang-dev review perf"),
            Some(Command::Review(vec!["perf".into()])),
            "unknown lanes are kept for the reply"
        );
        assert_eq!(p("@jonggrang-dev pickup"), Some(Command::Pickup));
        assert_eq!(p("@jonggrang-dev pick up please"), Some(Command::Pickup));
        assert_eq!(p("@jonggrang-dev pick-up"), Some(Command::Pickup));
        assert_eq!(p("@jonggrang-dev stop."), Some(Command::Stop));
        assert_eq!(p("@jonggrang-dev STOP the team"), Some(Command::Stop));
    }

    #[test]
    fn free_text_is_a_question() {
        assert_eq!(
            p("@jonggrang-dev why does the gate fail?\nIt worked yesterday."),
            Some(Command::Ask(
                "why does the gate fail?\nIt worked yesterday.".into()
            ))
        );
        assert_eq!(
            p("Thanks @jonggrang-dev"),
            Some(Command::Ask(String::new()))
        );
        assert_eq!(
            p("@jonggrang-dev reviewing is slow"),
            Some(Command::Ask("reviewing is slow".into())),
            "a word that starts with a command is not that command"
        );
    }

    #[test]
    fn no_mention_no_command() {
        assert_eq!(p("review please"), None);
        assert_eq!(p("@jonggrang-devx review"), None, "another login");
        assert_eq!(p("mail jonggrang-dev@example.org"), None);
        assert_eq!(p("@@jonggrang-dev review"), None);
        assert_eq!(p("> @jonggrang-dev review\nthat was last week"), None);
        assert_eq!(p("```\n@jonggrang-dev pickup\n```\nsee above"), None);
        assert_eq!(p("run `@jonggrang-dev pickup` to start"), None);
        assert_eq!(
            p("> @jonggrang-dev review\n@jonggrang-dev stop"),
            Some(Command::Stop),
            "the live line counts"
        );
    }

    #[test]
    fn switches() {
        assert_eq!(Command::Pickup.switch(), "pickup");
        assert_eq!(Command::Stop.switch(), "pickup");
        assert_eq!(Command::Review(vec![]).switch(), "review");
        assert_eq!(Command::Ask(String::new()).switch(), "relay");
    }
}
