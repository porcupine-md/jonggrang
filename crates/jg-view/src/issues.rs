//! The Issues view's data: the repository's open issues and one issue with
//! its comments, as `jonggrang issues list --json` and `jonggrang issues
//! show N --json` print them. These types are that contract: jg-cli builds
//! them from gh or glab, the viewer reads them back.
//!
//! The viewer never calls gh or glab itself. [`Source`] runs the jonggrang
//! binary in a background thread and sends the reply over a channel, so the
//! UI never waits on the network.
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

/// How often the list is read again while the tab shows.
pub const REFRESH_SECS: u64 = 60;

/// One open issue in the list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub number: u64,
    pub title: String,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub assignees: Vec<String>,
    #[serde(default)]
    pub author: String,
    /// Unix seconds.
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub comments: usize,
    #[serde(default)]
    pub url: String,
    /// What picked it up: `branch issue-12-…` or `task gh-12-…`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picked: Option<String>,
}

/// One comment on an issue.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub created_at: i64,
}

/// One issue with its body and comments.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detail {
    pub number: u64,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub created_at: i64,
    /// `open` or `closed`.
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub assignees: Vec<String>,
    #[serde(default)]
    pub comments: Vec<Comment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picked: Option<String>,
}

/// `jonggrang issues list --json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListReply {
    /// `github` or `gitlab`.
    #[serde(default)]
    pub forge: String,
    /// Why there is no list, with the fix (`gh auth login`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub issues: Vec<Row>,
}

/// `jonggrang issues show N --json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShowReply {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<Detail>,
}

/// `jonggrang issues pickup|pr N --json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionReply {
    pub ok: bool,
    /// One line for the user.
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// Unix seconds of an RFC 3339 time (`2026-12-24T10:00:00Z`,
/// `2026-12-24T10:00:00.123+07:00`). 0 when it does not parse.
pub fn parse_time(s: &str) -> i64 {
    let s = s.trim();
    let num = |a: usize, b: usize| s.get(a..b).and_then(|x| x.parse::<i64>().ok());
    let (Some(y), Some(mo), Some(d), Some(h), Some(mi), Some(se)) = (
        num(0, 4),
        num(5, 7),
        num(8, 10),
        num(11, 13),
        num(14, 16),
        num(17, 19),
    ) else {
        return 0;
    };
    // Days from civil (Howard Hinnant's algorithm).
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let mut t = days * 86_400 + h * 3600 + mi * 60 + se;
    // The zone: Z, or ±hh:mm after the seconds (and any fraction).
    let rest = &s[19.min(s.len())..];
    let rest = rest.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    if let Some(sign) = rest.chars().next().filter(|c| *c == '+' || *c == '-') {
        let z = &rest[1..];
        let zh = z.get(0..2).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
        let zm = z.get(3..5).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
        let off = zh * 3600 + zm * 60;
        t -= if sign == '+' { off } else { -off };
    }
    t
}

/// The jonggrang binary and project root the viewer asks for issue data.
#[derive(Debug, Clone)]
pub struct Source {
    pub exe: PathBuf,
    pub root: PathBuf,
}

impl Source {
    /// Run `jonggrang --root ROOT --json issues ARGS…` in a thread and send
    /// `wrap(stdout, stderr)` on `tx`.
    fn spawn<F>(&self, args: Vec<String>, tx: Sender<Msg>, wrap: F)
    where
        F: FnOnce(String, String) -> Msg + Send + 'static,
    {
        let exe = self.exe.clone();
        let root = self.root.clone();
        std::thread::spawn(move || {
            let out = Command::new(&exe)
                .arg("--root")
                .arg(&root)
                .arg("--json")
                .arg("issues")
                .args(&args)
                .current_dir(&root)
                .stdin(Stdio::null())
                .output();
            let msg = match out {
                Ok(o) => wrap(
                    String::from_utf8_lossy(&o.stdout).into_owned(),
                    String::from_utf8_lossy(&o.stderr).into_owned(),
                ),
                Err(e) => wrap(String::new(), format!("run {}: {e}", exe.display())),
            };
            let _ = tx.send(msg);
        });
    }
}

/// A reply from a background call.
#[derive(Debug)]
pub enum Msg {
    List(ListReply),
    Show(u64, Result<Detail, String>),
    /// A pickup or PR finished: the line to show.
    Done(ActionReply),
}

/// What `y` confirms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Pickup(u64),
    Pr(u64),
}

/// The last line of `stderr` that says something, for an error.
fn last_line(stderr: &str) -> String {
    stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("no output")
        .to_string()
}

/// The Issues view's state.
pub struct Issues {
    pub rows: Vec<Row>,
    /// Index into [`Issues::visible`].
    pub sel: usize,
    pub scroll: usize,
    /// The `/` filter in effect.
    pub filter: String,
    /// `/` is being typed.
    pub input: Option<String>,
    /// Why there is no list (no forge CLI, logged out, …).
    pub error: Option<String>,
    pub forge: String,
    /// The list was read at least once.
    pub loaded: bool,
    pub loading: bool,
    pub details: HashMap<u64, Detail>,
    pub detail_errors: HashMap<u64, String>,
    pub fetching: HashSet<u64>,
    /// First row of the detail pane at the top.
    pub dscroll: usize,
    /// The detail pane's rendered rows: (width, number, rows).
    pub dlines: Option<(usize, u64, Vec<ratatui::text::Line<'static>>)>,
    /// Asked, waiting for `y`.
    pub confirm: Option<Action>,
    /// A pickup or PR is running: what it is.
    pub busy: Option<String>,
    pub fetched_at: Option<Instant>,
    /// A fixed "now" for ages (tests); `None` is the clock.
    pub clock: Option<i64>,
    pub source: Option<Source>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

impl Default for Issues {
    fn default() -> Issues {
        let (tx, rx) = channel();
        Issues {
            rows: vec![],
            sel: 0,
            scroll: 0,
            filter: String::new(),
            input: None,
            error: None,
            forge: String::new(),
            loaded: false,
            loading: false,
            details: HashMap::new(),
            detail_errors: HashMap::new(),
            fetching: HashSet::new(),
            dscroll: 0,
            dlines: None,
            confirm: None,
            busy: None,
            fetched_at: None,
            clock: None,
            source: None,
            tx,
            rx,
        }
    }
}

impl Issues {
    /// An empty view that reads its data from `source`.
    pub fn with_source(source: Option<Source>) -> Issues {
        Issues {
            source,
            ..Issues::default()
        }
    }

    /// Rows that match the filter (number, title, labels, people), in order.
    pub fn visible(&self) -> Vec<&Row> {
        let q = self
            .input
            .as_deref()
            .unwrap_or(&self.filter)
            .trim()
            .to_lowercase();
        self.rows
            .iter()
            .filter(|r| {
                if q.is_empty() {
                    return true;
                }
                let hay = format!(
                    "#{} {} {} {} @{}",
                    r.number,
                    r.title,
                    r.labels.join(" "),
                    r.assignees
                        .iter()
                        .map(|a| format!("@{a}"))
                        .collect::<Vec<_>>()
                        .join(" "),
                    r.author
                )
                .to_lowercase();
                q.split_whitespace().all(|w| hay.contains(w))
            })
            .collect()
    }

    pub fn selected(&self) -> Option<&Row> {
        self.visible().get(self.sel).copied()
    }

    /// Take a list reply, keeping the selected issue.
    pub fn set_list(&mut self, r: ListReply) {
        let keep = self.selected().map(|r| r.number);
        self.loaded = true;
        self.loading = false;
        self.fetched_at = Some(Instant::now());
        self.forge = r.forge;
        self.error = r.error;
        self.rows = r.issues;
        // A detail keeps the list's picked mark in step.
        for row in &self.rows {
            if let Some(d) = self.details.get_mut(&row.number) {
                d.picked = row.picked.clone();
            }
        }
        let n = self.visible().len();
        self.sel = keep
            .and_then(|k| self.visible().iter().position(|r| r.number == k))
            .unwrap_or(self.sel)
            .min(n.saturating_sub(1));
        self.dlines = None;
    }

    /// Keep the selection inside `h` visible rows.
    pub fn follow(&mut self, h: usize) {
        let h = h.max(1);
        let n = self.visible().len();
        self.sel = self.sel.min(n.saturating_sub(1));
        if self.sel < self.scroll {
            self.scroll = self.sel;
        } else if self.sel >= self.scroll + h {
            self.scroll = self.sel + 1 - h;
        }
        self.scroll = self.scroll.min(n.saturating_sub(h));
    }

    /// Read the list again in the background (no source: nothing).
    pub fn fetch_list(&mut self) {
        let Some(src) = &self.source else {
            return;
        };
        if self.loading {
            return;
        }
        self.loading = true;
        src.spawn(vec!["list".into()], self.tx.clone(), |out, err| {
            Msg::List(
                serde_json::from_str(out.trim()).unwrap_or_else(|_| ListReply {
                    error: Some(last_line(&err)),
                    ..ListReply::default()
                }),
            )
        });
    }

    /// Read issue `n` with its comments in the background, unless it is
    /// cached or on its way (`force`: read it again anyway).
    pub fn fetch_detail(&mut self, n: u64, force: bool) {
        let Some(src) = &self.source else {
            return;
        };
        if self.fetching.contains(&n) || (!force && self.details.contains_key(&n)) {
            return;
        }
        self.fetching.insert(n);
        src.spawn(
            vec!["show".into(), n.to_string()],
            self.tx.clone(),
            move |out, err| {
                let r: Option<ShowReply> = serde_json::from_str(out.trim()).ok();
                Msg::Show(
                    n,
                    match r {
                        Some(ShowReply { issue: Some(d), .. }) => Ok(d),
                        Some(ShowReply { error: Some(e), .. }) => Err(e),
                        _ => Err(last_line(&err)),
                    },
                )
            },
        );
    }

    /// Run a pickup or PR in the background.
    pub fn run(&mut self, a: Action) {
        let Some(src) = &self.source else {
            self.busy = None;
            return;
        };
        let (verb, n, what) = match a {
            Action::Pickup(n) => ("pickup", n, format!("picking up #{n}…")),
            Action::Pr(n) => ("pr", n, format!("opening a pull request for #{n}…")),
        };
        self.busy = Some(what);
        src.spawn(
            vec![verb.into(), n.to_string()],
            self.tx.clone(),
            |out, err| {
                Msg::Done(
                    serde_json::from_str(out.trim()).unwrap_or_else(|_| ActionReply {
                        ok: false,
                        message: last_line(&err),
                        ..ActionReply::default()
                    }),
                )
            },
        );
    }

    /// Queue a reply as if a background call sent it (tests).
    #[cfg(test)]
    pub fn inject(&self, m: Msg) {
        let _ = self.tx.send(m);
    }

    /// Replies that arrived, in order.
    pub fn drain(&mut self) -> Vec<Msg> {
        self.rx.try_iter().collect()
    }

    /// Is the list older than [`REFRESH_SECS`]?
    pub fn stale(&self) -> bool {
        self.fetched_at
            .is_none_or(|t| t.elapsed().as_secs() >= REFRESH_SECS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(n: u64, title: &str, labels: &[&str]) -> Row {
        Row {
            number: n,
            title: title.into(),
            labels: labels.iter().map(|s| s.to_string()).collect(),
            ..Row::default()
        }
    }

    #[test]
    fn times_parse() {
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), 0);
        assert_eq!(parse_time("2026-12-24T10:00:00Z"), 1_798_106_400);
        assert_eq!(parse_time("2026-12-24T17:00:00.123+07:00"), 1_798_106_400);
        assert_eq!(parse_time("2026-12-24T05:00:00-05:00"), 1_798_106_400);
        assert_eq!(parse_time("nope"), 0);
    }

    #[test]
    fn the_filter_matches_number_title_and_labels_and_keeps_the_selection() {
        let mut s = Issues::default();
        s.set_list(ListReply {
            forge: "github".into(),
            error: None,
            issues: vec![
                row(3, "Login fails", &["bug"]),
                row(2, "Dark mode", &["ui"]),
                row(1, "Crash on start", &["bug"]),
            ],
        });
        assert_eq!(s.visible().len(), 3);
        s.filter = "bug".into();
        let v: Vec<u64> = s.visible().iter().map(|r| r.number).collect();
        assert_eq!(v, [3, 1]);
        s.filter = "#2".into();
        assert_eq!(s.visible()[0].number, 2);
        s.filter.clear();
        s.sel = 1;
        // A refresh with a new issue on top keeps #2 selected.
        s.set_list(ListReply {
            forge: "github".into(),
            error: None,
            issues: vec![
                row(4, "New", &[]),
                row(3, "Login fails", &["bug"]),
                row(2, "Dark mode", &["ui"]),
            ],
        });
        assert_eq!(s.selected().unwrap().number, 2);
    }

    #[test]
    fn replies_round_trip() {
        let r = ListReply {
            forge: "gitlab".into(),
            error: None,
            issues: vec![Row {
                picked: Some("branch issue-1-x".into()),
                ..row(1, "x", &[])
            }],
        };
        let s = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<ListReply>(&s).unwrap(), r);
    }
}
