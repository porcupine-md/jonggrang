//! Token and cost use read from a harness's own session file, a little at a
//! time: each hook call reads what was appended since the last call (the
//! cursor in the ledger) and adds it to the agent's current task.
//!
//! | Harness | File (hook payload) | Per line |
//! |---|---|---|
//! | Claude Code | `transcript_path` | `type: assistant` with `message.usage` (`input_tokens`, `output_tokens`, `cache_read_input_tokens`, `cache_creation_input_tokens`); one API message is written as several lines with the same `message.id`, counted once. `type: cost-state` carries the session's running `totalCostUSD` when Claude Code writes it. |
//! | Pi | `session_file` (sent by the jonggrang extension) | `message.role: assistant` with `message.usage` (`input`, `output`, `cacheRead`, `cacheWrite`, `cost.total`) |
//!
//! Other harnesses send neither, and record nothing.
use jg_proto::Usage;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Where reading stopped in one file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Cursor {
    /// Bytes read so far (always at a line end).
    pub offset: u64,
    /// The last assistant message id counted (Claude repeats it per line).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_id: Option<String>,
    /// The last running session cost seen (Claude `cost-state`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_total: Option<f64>,
}

impl Cursor {
    pub fn parse(s: Option<&str>) -> Cursor {
        s.and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }
}

/// The session file a hook payload names, if any.
pub fn source(raw: &Value) -> Option<&str> {
    ["transcript_path", "session_file"]
        .iter()
        .find_map(|k| raw.get(*k).and_then(Value::as_str))
        .filter(|s| !s.is_empty())
}

/// Read `path` from `cur` to its last complete line. Returns the usage in
/// that stretch and the new cursor; `None` when the file cannot be read.
/// A file shorter than the cursor (replaced or truncated) is read again
/// from the start.
pub fn read_new(path: &Path, cur: &Cursor) -> Option<(Usage, Cursor)> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut cur = cur.clone();
    if len < cur.offset {
        cur = Cursor::default();
    }
    if len == cur.offset {
        return Some((Usage::default(), cur));
    }
    f.seek(SeekFrom::Start(cur.offset)).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    let Some(end) = buf.iter().rposition(|b| *b == b'\n') else {
        return Some((Usage::default(), cur));
    };
    let (usage, mut next) = scan(&buf[..=end], &cur);
    next.offset = cur.offset + end as u64 + 1;
    Some((usage, next))
}

/// Sum the usage in complete JSONL `lines` after `cur` (offset not moved).
pub fn scan(lines: &[u8], cur: &Cursor) -> (Usage, Cursor) {
    let mut total = Usage::default();
    let mut next = cur.clone();
    for line in lines.split(|b| *b == b'\n') {
        if line.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        if v.get("type").and_then(Value::as_str) == Some("cost-state") {
            if let Some(t) = v.get("totalCostUSD").and_then(Value::as_f64) {
                let d = t - next.cost_total.unwrap_or(0.0);
                if d > 0.0 {
                    total = total.add(&Usage {
                        cost_usd: Some(d),
                        ..Default::default()
                    });
                }
                next.cost_total = Some(t);
            }
            continue;
        }
        let Some(m) = v.get("message") else { continue };
        let assistant = v.get("type").and_then(Value::as_str) == Some("assistant")
            || m.get("role").and_then(Value::as_str) == Some("assistant");
        let Some(u) = m.get("usage").filter(|_| assistant) else {
            continue;
        };
        if let Some(id) = m.get("id").and_then(Value::as_str) {
            if next.last_id.as_deref() == Some(id) {
                continue;
            }
            next.last_id = Some(id.to_string());
        }
        total = total.add(&message_usage(u));
    }
    (total, next)
}

/// One assistant message's usage, Claude or Pi spelling.
fn message_usage(u: &Value) -> Usage {
    let n = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| u.get(*k).and_then(Value::as_u64))
            .unwrap_or(0)
    };
    Usage {
        input: n(&["input_tokens", "input"]),
        output: n(&["output_tokens", "output"]),
        cache_read: n(&["cache_read_input_tokens", "cacheRead"]),
        cache_write: n(&["cache_creation_input_tokens", "cacheWrite"]),
        cost_usd: u.pointer("/cost/total").and_then(Value::as_f64),
    }
}

/// Compact token count, at most 5 characters: `950`, `1.2k`, `332k`,
/// `4.5M`, `12M`.
pub fn fmt_tokens(n: u64) -> String {
    let x = n as f64;
    match n {
        0..=999 => n.to_string(),
        1_000..=9_949 => format!("{:.1}k", x / 1e3),
        9_950..=999_499 => format!("{:.0}k", x / 1e3),
        999_500..=9_949_999 => format!("{:.1}M", x / 1e6),
        _ => format!("{:.0}M", x / 1e6),
    }
}

/// `$1.23`, or `—` when no cost is known.
pub fn fmt_cost(c: Option<f64>) -> String {
    match c {
        Some(c) => format!("${c:.2}"),
        None => "—".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE: &str = r#"{"type":"user","message":{"role":"user","content":"hi"}}
{"type":"assistant","message":{"id":"m1","model":"claude-opus-5-5","usage":{"input_tokens":2,"output_tokens":53,"cache_read_input_tokens":22252,"cache_creation_input_tokens":17728}}}
{"type":"assistant","message":{"id":"m1","model":"claude-opus-5-5","usage":{"input_tokens":2,"output_tokens":53,"cache_read_input_tokens":22252,"cache_creation_input_tokens":17728}}}
{"type":"assistant","message":{"id":"m2","usage":{"input_tokens":1,"output_tokens":10,"cache_read_input_tokens":100,"cache_creation_input_tokens":0}}}
{"type":"cost-state","totalCostUSD":0.25}
"#;

    const PI: &str = r#"{"type":"session","id":"s"}
{"type":"message","id":"a","message":{"role":"user","content":[]}}
{"type":"message","id":"b","message":{"role":"assistant","model":"grok","usage":{"input":100,"output":20,"cacheRead":5,"cacheWrite":0,"totalTokens":125,"cost":{"total":0.0125}}}}
{"type":"message","id":"c","message":{"role":"assistant","usage":{"input":10,"output":2,"cacheRead":0,"cacheWrite":3,"cost":{"total":0.0025}}}}
"#;

    #[test]
    fn claude_lines_count_each_message_once_and_take_the_cost_delta() {
        let (u, c) = scan(CLAUDE.as_bytes(), &Cursor::default());
        assert_eq!(
            u,
            Usage {
                input: 3,
                output: 63,
                cache_read: 22352,
                cache_write: 17728,
                cost_usd: Some(0.25),
            }
        );
        assert_eq!(c.last_id.as_deref(), Some("m2"));
        assert_eq!(c.cost_total, Some(0.25));
        // The running cost grows: only the difference counts.
        let (u, _) = scan(br#"{"type":"cost-state","totalCostUSD":0.40}"#, &c);
        assert!((u.cost_usd.unwrap() - 0.15).abs() < 1e-9, "{u:?}");
        assert_eq!(u.tokens(), 0);
    }

    #[test]
    fn pi_lines_carry_tokens_and_cost() {
        let (u, _) = scan(PI.as_bytes(), &Cursor::default());
        assert_eq!(
            (u.input, u.output, u.cache_read, u.cache_write),
            (110, 22, 5, 3)
        );
        assert!((u.cost_usd.unwrap() - 0.015).abs() < 1e-9, "{u:?}");
    }

    #[test]
    fn read_new_reads_only_appended_complete_lines() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("t.jsonl");
        let lines: Vec<&str> = CLAUDE.lines().collect();
        std::fs::write(&p, format!("{}\n{}\n{}", lines[0], lines[1], lines[2])).unwrap();
        // The third line has no newline yet: not read.
        let (u, c) = read_new(&p, &Cursor::default()).unwrap();
        assert_eq!(u.output, 53);
        // Finish it and append m2: m1's repeat is skipped across calls.
        std::fs::write(
            &p,
            format!("{}\n{}\n{}\n{}\n", lines[0], lines[1], lines[2], lines[3]),
        )
        .unwrap();
        let (u, c) = read_new(&p, &c).unwrap();
        assert_eq!(u.output, 10, "{u:?}");
        let (u, c2) = read_new(&p, &c).unwrap();
        assert!(u.is_empty());
        assert_eq!(c2, c);
        // A replaced, shorter file starts over.
        std::fs::write(&p, format!("{}\n", lines[3])).unwrap();
        let (u, _) = read_new(&p, &Cursor { last_id: None, ..c }).unwrap();
        assert_eq!(u.output, 10);
        assert!(read_new(&d.path().join("missing"), &Cursor::default()).is_none());
    }

    #[test]
    fn cursor_round_trips_and_tolerates_junk() {
        let c = Cursor {
            offset: 42,
            last_id: Some("m".into()),
            cost_total: None,
        };
        assert_eq!(Cursor::parse(Some(&c.to_json())), c);
        assert_eq!(Cursor::parse(Some("not json")), Cursor::default());
        assert_eq!(Cursor::parse(None), Cursor::default());
    }

    #[test]
    fn formats() {
        assert_eq!(fmt_tokens(950), "950");
        assert_eq!(fmt_tokens(1_234), "1.2k");
        assert_eq!(fmt_tokens(12_345), "12k");
        assert_eq!(fmt_tokens(332_000), "332k");
        assert_eq!(fmt_tokens(999_999), "1.0M");
        assert_eq!(fmt_tokens(4_500_000), "4.5M");
        assert_eq!(fmt_tokens(12_400_000), "12M");
        assert_eq!(fmt_cost(Some(1.234)), "$1.23");
        assert_eq!(fmt_cost(None), "—");
    }
}
