//! The session picker `jonggrang attach` shows at start when there is more
//! than one candi session (local, or on the `--remote` host).
//!
//! A centered table like candi's Sessions menu: running sessions (●) first,
//! then stopped ones (○); name, spaces, panes and the jonggrang teams in it.
//! The project's own session is preselected and marked `◂ project`. ↵
//! attaches (a stopped session is started), q or esc quits.
//!
//! [`decide`] says whether the picker runs at all: never with `--session`,
//! off a terminal, or with at most one session. [`Picker`] is pure (keys
//! in, [`Pick`] out); [`run`] draws it on the terminal. The sessions are
//! the up wizard's [`SessionInfo`] (`onboard::up::gather_sessions` locally,
//! [`parse_remote_sessions`] for a remote host).
use crate::onboard::up::SessionInfo;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use ratatui::Frame;

const ACCENT: Color = Color::Cyan;
const MARK: &str = " ◂ project";

/// What `attach` does after [`decide`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// No picker: the behaviour without one (`--session`, else the
    /// recorded or default session).
    Default,
    /// Attach to this session.
    Session(String),
    /// The user quit the picker: attach to nothing.
    Quit,
}

/// Whether `attach` shows the picker: only on a terminal, without
/// `--session`, and with more than one session to choose from.
pub fn wants_picker(sessions: usize, explicit: bool, tty: bool) -> bool {
    !explicit && tty && sessions > 1
}

/// The attach decision: no picker ([`wants_picker`]) is [`Choice::Default`],
/// except that exactly one session is attached to directly; otherwise
/// `run` shows the picker (`None` = quit).
pub fn decide(
    sessions: Vec<SessionInfo>,
    recorded: Option<String>,
    explicit: bool,
    tty: bool,
    run: impl FnOnce(Picker) -> anyhow::Result<Option<String>>,
) -> anyhow::Result<Choice> {
    if explicit || !tty {
        return Ok(Choice::Default);
    }
    if !wants_picker(sessions.len(), explicit, tty) {
        return Ok(match sessions.into_iter().next() {
            Some(s) => Choice::Session(s.name),
            None => Choice::Default,
        });
    }
    Ok(match run(Picker::new(sessions, recorded))? {
        Some(name) => Choice::Session(name),
        None => Choice::Quit,
    })
}

/// Both stdin and stdout are terminals.
pub fn is_tty() -> bool {
    use std::io::IsTerminal;
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

/// Sessions from `jonggrang runtime session list --json` (run on a remote
/// host): name and running state; spaces and panes are not reported.
pub fn parse_remote_sessions(json: &str) -> anyhow::Result<Vec<SessionInfo>> {
    let v: serde_json::Value = serde_json::from_str(json.trim())?;
    let list = v
        .get("sessions")
        .and_then(|s| s.as_array())
        .ok_or_else(|| anyhow::anyhow!("no `sessions` in the session list"))?;
    let mut out: Vec<SessionInfo> = list
        .iter()
        .filter_map(|s| {
            let name = s.get("name")?.as_str()?;
            jg_runtime::valid_session_name(name).then(|| SessionInfo {
                name: name.to_string(),
                running: s.get("running").and_then(|r| r.as_bool()).unwrap_or(false),
                spaces: 0,
                panes: 0,
                teams: vec![],
            })
        })
        .collect();
    sort(&mut out);
    Ok(out)
}

fn sort(v: &mut [SessionInfo]) {
    v.sort_by(|a, b| b.running.cmp(&a.running).then(a.name.cmp(&b.name)));
}

/// What the user picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    Attach(String),
    Quit,
}

/// The picker's state.
#[derive(Debug, Clone)]
pub struct Picker {
    /// Running first, then stopped, each by name.
    pub rows: Vec<SessionInfo>,
    pub cursor: usize,
    /// The project's session, preselected and marked.
    pub recorded: Option<String>,
    /// Show the spaces and panes columns (local sessions; a remote list has
    /// no counts).
    pub counts: bool,
    /// `on <host>` in the title, for a remote host.
    pub host: Option<String>,
    /// Extra text after a team's name, e.g. `myproj` → `3 ag 5/9`.
    pub team_detail: Option<(String, String)>,
}

impl Picker {
    pub fn new(mut rows: Vec<SessionInfo>, recorded: Option<String>) -> Self {
        sort(&mut rows);
        let cursor = recorded
            .as_deref()
            .and_then(|r| rows.iter().position(|s| s.name == r))
            .unwrap_or(0);
        Picker {
            rows,
            cursor,
            recorded,
            counts: true,
            host: None,
            team_detail: None,
        }
    }

    /// Handle a key; `Some` ends the picker.
    pub fn key(&mut self, k: KeyEvent) -> Option<Pick> {
        let last = self.rows.len().saturating_sub(1);
        match k.code {
            KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                return Some(Pick::Quit)
            }
            KeyCode::Char('q') | KeyCode::Esc => return Some(Pick::Quit),
            KeyCode::Up | KeyCode::Char('k') => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.cursor = (self.cursor + 1).min(last),
            KeyCode::Home | KeyCode::Char('g') => self.cursor = 0,
            KeyCode::End | KeyCode::Char('G') => self.cursor = last,
            KeyCode::Enter => {
                return self
                    .rows
                    .get(self.cursor)
                    .map(|s| Pick::Attach(s.name.clone()))
            }
            _ => {}
        }
        None
    }

    fn name_cell(&self, s: &SessionInfo) -> String {
        if self.recorded.as_deref() == Some(s.name.as_str()) {
            format!("{}{MARK}", s.name)
        } else {
            s.name.clone()
        }
    }

    fn team_cell(&self, s: &SessionInfo) -> String {
        if !s.running {
            return String::new();
        }
        if s.teams.is_empty() {
            return "—".into();
        }
        s.teams
            .iter()
            .map(|t| match &self.team_detail {
                Some((p, d)) if p == t => format!("{t} {d}"),
                _ => t.clone(),
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The table: header first, then one line per row (no styling).
    pub fn table(&self) -> Vec<String> {
        let w = |s: &str| s.chars().count();
        let name_w = self
            .rows
            .iter()
            .map(|s| w(&self.name_cell(s)))
            .chain([w("session")])
            .max()
            .unwrap_or(7);
        let count = |n: usize, running: bool| {
            if running {
                n.to_string()
            } else {
                String::new()
            }
        };
        let mut out = Vec::new();
        if self.counts {
            out.push(format!(
                "   {:<name_w$}  {:>6}  {:>5}  team",
                "session", "spaces", "panes"
            ));
        } else {
            out.push(format!("   {:<name_w$}  state", "session"));
        }
        for s in &self.rows {
            let dot = if s.running { "●" } else { "○" };
            let line = if self.counts {
                format!(
                    " {dot} {:<name_w$}  {:>6}  {:>5}  {}",
                    self.name_cell(s),
                    count(s.spaces, s.running),
                    count(s.panes, s.running),
                    self.team_cell(s)
                )
            } else {
                format!(
                    " {dot} {:<name_w$}  {}",
                    self.name_cell(s),
                    if s.running { "running" } else { "stopped" }
                )
            };
            out.push(line.trim_end().to_string());
        }
        out
    }
}

fn draw(f: &mut Frame, p: &Picker) {
    let area = f.area();
    let table = p.table();
    let keys = " ↑↓ move · ↵ attach (a stopped one is started) · q quit ";
    let title = match &p.host {
        Some(h) => format!(" Sessions on {h} "),
        None => " Sessions ".to_string(),
    };
    let inner_w = table
        .iter()
        .map(|l| l.chars().count())
        .chain([keys.chars().count(), title.chars().count()])
        .max()
        .unwrap_or(20)
        + 2;
    let w = (inner_w as u16 + 2).min(area.width);
    // Rows, header, blank, keys.
    let h = (table.len() as u16 + 4).min(area.height);
    let rect = Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 2,
        width: w,
        height: h,
    };
    let rows_h = h.saturating_sub(4) as usize;
    let first = p.cursor.saturating_sub(rows_h.saturating_sub(1));
    let dim = Style::default().fg(Color::DarkGray);
    let mut lines = vec![Line::styled(table[0].clone(), dim)];
    for (i, text) in table.iter().enumerate().skip(1 + first).take(rows_h) {
        let row = i - 1;
        let s = &p.rows[row];
        let mut st = if s.running { Style::default() } else { dim };
        if row == p.cursor {
            st = st.add_modifier(Modifier::REVERSED);
        }
        let (dot, rest) = text.split_at(text.char_indices().nth(2).map_or(0, |(i, _)| i));
        lines.push(Line::from(vec![
            Span::styled(
                dot.to_string(),
                Style::default().fg(if s.running {
                    Color::Green
                } else {
                    Color::DarkGray
                }),
            ),
            Span::styled(format!("{rest:<w$}", w = inner_w.saturating_sub(3)), st),
        ]));
    }
    lines.push(Line::raw(""));
    lines.push(Line::styled(keys, Style::default().fg(ACCENT)));
    f.render_widget(Clear, rect);
    f.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .title(Span::styled(
                    title,
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                )),
        ),
        rect,
    );
}

/// Show the picker on this terminal: `Some(session)` on ↵, `None` on quit.
pub fn run(mut p: Picker) -> anyhow::Result<Option<String>> {
    let mut term = ratatui::init();
    let res = (|| -> anyhow::Result<Option<String>> {
        loop {
            term.draw(|f| draw(f, &p))?;
            let Event::Key(k) = crate::onboard::read_event("jonggrang attach")? else {
                continue;
            };
            if k.kind != KeyEventKind::Press {
                continue;
            }
            match p.key(k) {
                Some(Pick::Attach(s)) => return Ok(Some(s)),
                Some(Pick::Quit) => return Ok(None),
                None => {}
            }
        }
    })();
    ratatui::restore();
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(name: &str, running: bool) -> SessionInfo {
        SessionInfo {
            name: name.into(),
            running,
            spaces: if running { 2 } else { 0 },
            panes: if running { 5 } else { 0 },
            teams: vec![],
        }
    }

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    fn never(_: Picker) -> anyhow::Result<Option<String>> {
        panic!("the picker must not be shown")
    }

    #[test]
    fn attach_picker_only_with_more_than_one_session() {
        assert_eq!(
            decide(vec![], None, false, true, never).unwrap(),
            Choice::Default
        );
        assert_eq!(
            decide(vec![s("a", false)], Some("b".into()), false, true, never).unwrap(),
            Choice::Session("a".into())
        );
        let mut shown = false;
        let c = decide(vec![s("a", true), s("b", false)], None, false, true, |_| {
            shown = true;
            Ok(Some("b".into()))
        })
        .unwrap();
        assert!(shown);
        assert_eq!(c, Choice::Session("b".into()));
        let q = decide(vec![s("a", true), s("b", true)], None, false, true, |_| {
            Ok(None)
        });
        assert_eq!(q.unwrap(), Choice::Quit);
    }

    #[test]
    fn attach_session_flag_and_non_tty_skip_the_picker() {
        let two = || vec![s("a", true), s("b", true)];
        assert_eq!(
            decide(two(), None, true, true, never).unwrap(),
            Choice::Default
        );
        assert_eq!(
            decide(two(), None, false, false, never).unwrap(),
            Choice::Default
        );
        // Even one session: off a terminal, today's behaviour.
        assert_eq!(
            decide(vec![s("a", true)], None, false, false, never).unwrap(),
            Choice::Default
        );
        assert!(!wants_picker(2, true, true));
        assert!(!wants_picker(2, false, false));
        assert!(!wants_picker(1, false, true));
        assert!(wants_picker(2, false, true));
    }

    #[test]
    fn attach_picker_preselects_and_marks_the_recorded_session() {
        let rows = vec![s("zed", false), s("alpha", true), s("proj", true)];
        let p = Picker::new(rows.clone(), Some("proj".into()));
        // Running first by name, then stopped.
        let names: Vec<&str> = p.rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["alpha", "proj", "zed"]);
        assert_eq!(p.cursor, 1);
        let t = p.table();
        assert!(t[2].contains("proj ◂ project"), "{t:?}");
        assert!(t[1].starts_with(" ● alpha"), "{t:?}");
        assert!(t[3].starts_with(" ○ zed"), "{t:?}");
        // Unknown recorded session: the first row.
        assert_eq!(Picker::new(rows, Some("gone".into())).cursor, 0);
    }

    #[test]
    fn attach_picker_keys() {
        let mut p = Picker::new(vec![s("a", true), s("b", true), s("c", false)], None);
        assert_eq!(p.key(key(KeyCode::Up)), None);
        assert_eq!(p.cursor, 0);
        p.key(key(KeyCode::Down));
        p.key(key(KeyCode::Char('j')));
        p.key(key(KeyCode::Down));
        assert_eq!(p.cursor, 2);
        assert_eq!(p.key(key(KeyCode::Enter)), Some(Pick::Attach("c".into())));
        assert_eq!(p.key(key(KeyCode::Char('q'))), Some(Pick::Quit));
        assert_eq!(p.key(key(KeyCode::Esc)), Some(Pick::Quit));
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(p.key(ctrl_c), Some(Pick::Quit));
    }

    #[test]
    fn attach_picker_team_column() {
        let mut a = s("a", true);
        a.teams = vec!["proj".into(), "other".into()];
        let mut p = Picker::new(vec![a, s("b", true), s("c", false)], None);
        p.team_detail = Some(("proj".into(), "3 ag 5/9".into()));
        let t = p.table();
        assert!(t[0].contains("spaces") && t[0].contains("team"), "{t:?}");
        assert!(t[1].ends_with("proj 3 ag 5/9, other"), "{t:?}");
        assert!(t[2].ends_with('—'), "{t:?}");
        assert!(t[3].ends_with('c'), "stopped rows have no counts: {t:?}");
    }

    #[test]
    fn remote_session_list_parsing() {
        let json = r#"{"sessions":[
            {"default":true,"name":"default","running":false,"session_dir":"/x","socket_path":"/x/s"},
            {"default":false,"name":"proj","running":true},
            {"name":"bad name!","running":true},
            {"name":"zz","running":true}
        ]}"#;
        let v = parse_remote_sessions(json).unwrap();
        let got: Vec<(&str, bool)> = v.iter().map(|s| (s.name.as_str(), s.running)).collect();
        assert_eq!(got, [("proj", true), ("zz", true), ("default", false)]);
        assert!(parse_remote_sessions("not json").is_err());
        assert!(parse_remote_sessions(r#"{"other":1}"#).is_err());
        let mut p = Picker::new(v, Some("proj".into()));
        p.counts = false;
        let t = p.table();
        assert!(t[0].contains("state") && !t[0].contains("spaces"), "{t:?}");
        assert!(
            t[1].contains("proj ◂ project") && t[1].ends_with("running"),
            "{t:?}"
        );
    }
}
