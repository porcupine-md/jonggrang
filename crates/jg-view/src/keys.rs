//! Binding tables: the keys each viewer screen takes, with the label the
//! hint bar and the help screen show. The bar and help are generated from
//! these tables, and tests send every listed key to the real handler, so a
//! hint cannot name a key that does nothing.
use crate::hints::Hint;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// One key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum K {
    Ch(char),
    Ctrl(char),
    Code(KeyCode),
}

impl K {
    pub fn event(self) -> KeyEvent {
        match self {
            K::Ch(c) => KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE),
            K::Ctrl(c) => KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL),
            K::Code(c) => KeyEvent::new(c, KeyModifiers::NONE),
        }
    }
}

pub const ENTER: K = K::Code(KeyCode::Enter);
pub const ESC: K = K::Code(KeyCode::Esc);
pub const TAB: K = K::Code(KeyCode::Tab);
pub const UP: K = K::Code(KeyCode::Up);
pub const DOWN: K = K::Code(KeyCode::Down);
pub const LEFT: K = K::Code(KeyCode::Left);
pub const RIGHT: K = K::Code(KeyCode::Right);
pub const PGUP: K = K::Code(KeyCode::PageUp);
pub const PGDN: K = K::Code(KeyCode::PageDown);
pub const SPACE: K = K::Ch(' ');

/// A binding: its keys, the label of the keys, a long and a short text.
/// `bar`: shown in the hint bar (else only in help); `review`: only when
/// the diff view can send review comments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bind {
    pub keys: &'static [K],
    pub label: &'static str,
    pub long: &'static str,
    pub short: &'static str,
    pub bar: bool,
    pub review: bool,
}

/// A binding shown in the hint bar.
pub const fn b(
    keys: &'static [K],
    label: &'static str,
    long: &'static str,
    short: &'static str,
) -> Bind {
    Bind {
        keys,
        label,
        long,
        short,
        bar: true,
        review: false,
    }
}

/// A binding listed in help only.
pub const fn h(keys: &'static [K], label: &'static str, long: &'static str) -> Bind {
    Bind {
        keys,
        label,
        long,
        short: long,
        bar: false,
        review: false,
    }
}

/// A hint-bar binding that needs review on (`v` select lines).
pub const fn r(
    keys: &'static [K],
    label: &'static str,
    long: &'static str,
    short: &'static str,
) -> Bind {
    Bind {
        keys,
        label,
        long,
        short,
        bar: true,
        review: true,
    }
}

/// The hint bar of `t`: its `bar` bindings (review ones only with review).
/// Labels follow the effective bindings (`[viewer.keys]`).
pub fn bar(t: &[Bind], review: bool) -> Vec<Hint> {
    let name = table_name(t).unwrap_or("");
    let m = viewer();
    t.iter()
        .filter(|x| x.bar && (review || !x.review))
        .map(|x| (m.relabel(name, x.label, Some(x.keys)), x.long, x.short))
        .collect()
}

/// The help screen: `(section title, tables)` in, `(title, [(label,
/// text)])` out. The first section holds the keys that work everywhere. A
/// binding whose keys that section, or an earlier binding of its own
/// section, already covers is left out: a key is explained once per screen
/// kind, since `n` or `⏎` mean different things in a file and in a diff.
pub fn help(
    sections: &[(&'static str, &[&[Bind]])],
) -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    let mut global: Vec<K> = vec![];
    let mut out = vec![];
    for (i, (title, tables)) in sections.iter().enumerate() {
        let mut seen = global.clone();
        let mut lines = vec![];
        for t in tables.iter() {
            let name = table_name(t).unwrap_or("");
            for x in t.iter() {
                if !x.keys.is_empty() && x.keys.iter().all(|k| seen.contains(k)) {
                    continue;
                }
                seen.extend_from_slice(x.keys);
                lines.push((viewer().relabel(name, x.label, Some(x.keys)), x.long));
            }
        }
        if i == 0 {
            global = seen;
        }
        if !lines.is_empty() {
            out.push((*title, lines));
        }
    }
    out
}

/// Every key event a table lists.
pub fn events(t: &[Bind]) -> Vec<(KeyEvent, &'static str)> {
    t.iter()
        .flat_map(|x| x.keys.iter().map(move |k| (k.event(), x.label)))
        .collect()
}

// ───────────────────── configurable bindings ─────────────────────
//
// `[board.keys]` and `[viewer.keys]` in the candi config map stable action
// names to keys. The handlers keep matching their default keys: a pressed
// key bound to an action is translated to that action's first default key
// before the handler sees it, and a default key whose action was moved away
// is swallowed. Hint bars and help relabel their keys the same way, so they
// show the keys that work.

/// One configurable action: its config name, default keys (the first is
/// what a rebound key is translated to) and the tables (screens) it works in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Action {
    pub name: &'static str,
    pub keys: &'static [K],
    pub tables: &'static [&'static str],
}

const fn a(name: &'static str, keys: &'static [K], tables: &'static [&'static str]) -> Action {
    Action { name, keys, tables }
}

const fn c(ch: char) -> K {
    K::Ch(ch)
}

/// Files-mode screens that share the global keys.
const G: &[&str] = &[
    "global",
    "tree",
    "diffs list",
    "view",
    "markdown",
    "diff",
    "uncommitted diff",
    "commits",
    "commit diff",
];
const DIFFS: &[&str] = &[
    "diff",
    "uncommitted diff",
    "commit diff",
    "diffview",
    "git patch",
];
const GIT_MAIN: &[&str] = &[
    "git status",
    "git files",
    "git conflict",
    "git branches",
    "git stash",
    "git log",
];
const TABS: &[&str] = &[
    "global",
    "tree",
    "diffs list",
    "view",
    "markdown",
    "diff",
    "uncommitted diff",
    "commits",
    "commit diff",
    "issues",
    "issue",
    "git status",
    "git files",
    "git conflict",
    "git branches",
    "git stash",
    "git log",
];
const MOVE: &[&str] = &[
    "tree",
    "diffs list",
    "view",
    "markdown",
    "diff",
    "uncommitted diff",
    "commits",
    "commit diff",
    "diffview",
    "issues",
    "issue",
    "git status",
    "git files",
    "git conflict",
    "git branches",
    "git stash",
    "git log",
    "git hunk_stage",
    "git hunk_unstage",
    "git lines",
    "git text",
    "git patch",
];
const PAGE: &[&str] = &[
    "view",
    "markdown",
    "issues",
    "issue",
    "git text",
    "diff",
    "uncommitted diff",
    "commit diff",
    "diffview",
    "git patch",
];
const HUNKS: &[&str] = &[
    "diff",
    "uncommitted diff",
    "commit diff",
    "diffview",
    "git patch",
    "git hunk_stage",
    "git hunk_unstage",
];
const FILES_STEP: &[&str] = &[
    "uncommitted diff",
    "commit diff",
    "diffview",
    "git patch",
    "git hunk_stage",
    "git hunk_unstage",
];
const HELP_T: &[&str] = &[
    "global",
    "tree",
    "diffs list",
    "view",
    "markdown",
    "diff",
    "uncommitted diff",
    "commits",
    "commit diff",
    "issues",
    "issue",
    "git status",
    "git files",
    "git conflict",
    "git branches",
    "git stash",
    "git log",
    "git hunk_stage",
    "git hunk_unstage",
    "git lines",
    "git text",
    "git patch",
];
const QUIT_T: &[&str] = &[
    "global",
    "tree",
    "diffs list",
    "view",
    "markdown",
    "diff",
    "uncommitted diff",
    "commits",
    "commit diff",
    "issues",
    "issue",
    "git status",
    "git files",
    "git conflict",
    "git branches",
    "git stash",
    "git log",
    "git text",
];

/// Every `[viewer.keys]` action. docs/keybindings.md lists them.
pub const VIEWER_ACTIONS: &[Action] = &[
    // everywhere
    a("tab_files", &[c('1')], TABS),
    a("tab_uncommitted", &[c('2')], TABS),
    a("tab_git", &[c('3')], TABS),
    a("tab_changes", &[c('4')], TABS),
    a("tab_issues", &[c('5')], TABS),
    a("help", &[c('?')], HELP_T),
    a("quit", &[c('q')], QUIT_T),
    a(
        "refresh",
        &[c('r')],
        &[
            "global",
            "tree",
            "diffs list",
            "view",
            "markdown",
            "diff",
            "uncommitted diff",
            "commits",
            "commit diff",
            "issues",
        ],
    ),
    a(
        "switch_focus",
        &[TAB],
        &[
            "global",
            "tree",
            "diffs list",
            "view",
            "markdown",
            "diff",
            "uncommitted diff",
            "commits",
            "commit diff",
            "issues",
            "issue",
        ],
    ),
    a("find_file", &[K::Ctrl('p')], G),
    a("toggle_uncommitted", &[c('D')], G),
    a("hidden_files", &[c('.')], G),
    // moving
    a("down", &[c('j'), DOWN], MOVE),
    a("up", &[c('k'), UP], MOVE),
    a("page_up", &[PGUP], PAGE),
    a("page_down", &[PGDN], PAGE),
    a("top", &[c('g')], PAGE),
    a("bottom", &[c('G')], PAGE),
    a("open", &[ENTER, c('l')], &["tree", "commits", "issues"]),
    a("close_dir", &[c('h'), LEFT], &["tree"]),
    a(
        "search",
        &[c('/')],
        &["tree", "diffs list", "view", "markdown", "issues"],
    ),
    // files
    a("next_match", &[c('n')], &["view", "markdown"]),
    a("prev_match", &[c('N')], &["view", "markdown"]),
    a("wrap", &[c('w')], &["view"]),
    a(
        "scroll_left",
        &[LEFT],
        &[
            "view",
            "markdown",
            "diff",
            "uncommitted diff",
            "commit diff",
            "diffview",
            "git patch",
        ],
    ),
    a(
        "scroll_right",
        &[RIGHT],
        &[
            "view",
            "markdown",
            "diff",
            "uncommitted diff",
            "commit diff",
            "diffview",
            "git patch",
        ],
    ),
    a("toggle_diff", &[c('d')], &["view", "markdown", "diff"]),
    a("markdown", &[c('m')], &["markdown"]),
    a("copy_all", &[c('Y')], &["view", "markdown"]),
    a("save_as", &[c('S')], &["view", "markdown", "tree"]),
    a("open_external", &[c('o')], &["view", "markdown", "tree"]),
    a("reveal", &[c('O')], &["view", "markdown", "tree"]),
    // diffs
    a("next_hunk", &[c('n')], HUNKS),
    a("prev_hunk", &[c('N')], HUNKS),
    a("next_file", &[c(']')], FILES_STEP),
    a("prev_file", &[c('[')], FILES_STEP),
    a("fold", &[ENTER], DIFFS),
    a("split", &[c('s')], HUNKS),
    a(
        "file_list",
        &[c('f')],
        &["uncommitted diff", "commit diff", "diffview", "git patch"],
    ),
    a(
        "select_lines",
        &[c('v')],
        &[
            "view",
            "markdown",
            "diff",
            "uncommitted diff",
            "commit diff",
            "diffview",
            "review",
        ],
    ),
    a(
        "send_review",
        &[c('S')],
        &[
            "diff",
            "uncommitted diff",
            "commit diff",
            "diffview",
            "queue",
        ],
    ),
    // issues
    a("pickup", &[c('p')], &["issues", "issue"]),
    a("open_pr", &[c('o')], &["issues", "issue"]),
    a("back_to_list", &[c('h'), LEFT], &["issue"]),
    // git
    a("git_next_panel", &[TAB, c('l')], GIT_MAIN),
    a("git_prev_panel", &[c('h')], &["git status"]),
    a(
        "git_open",
        &[ENTER],
        &[
            "git status",
            "git files",
            "git conflict",
            "git stash",
            "git log",
            "git hunk_stage",
            "git hunk_unstage",
            "git lines",
        ],
    ),
    a(
        "git_back",
        &[ESC, c('h')],
        &[
            "git hunk_stage",
            "git hunk_unstage",
            "git lines",
            "git text",
            "git patch",
        ],
    ),
    a(
        "git_commit",
        &[c('c')],
        &[
            "git status",
            "git files",
            "git log",
            "git hunk_stage",
            "git hunk_unstage",
        ],
    ),
    a(
        "git_push",
        &[c('P')],
        &["git status", "git branches", "git log"],
    ),
    a("git_pull", &[c('p')], &["git status", "git branches"]),
    a("git_fetch", &[c('f')], &["git status", "git branches"]),
    a(
        "git_stage",
        &[SPACE],
        &[
            "git files",
            "git conflict",
            "git hunk_stage",
            "git hunk_unstage",
            "git lines",
        ],
    ),
    a("git_stage_all", &[c('a')], &["git files"]),
    a(
        "git_discard",
        &[c('d')],
        &["git files", "git hunk_stage", "git lines"],
    ),
    a("git_tree", &[c('t')], &["git files"]),
    a("git_ignore", &[c('i')], &["git files"]),
    a("git_stash", &[c('s')], &["git files", "git stash"]),
    a("git_ours", &[c('o')], &["git conflict"]),
    a("git_theirs", &[c('t')], &["git conflict"]),
    a("git_both", &[c('b')], &["git conflict"]),
    a("git_checkout", &[SPACE, ENTER], &["git branches"]),
    a("git_new_branch", &[c('n')], &["git branches"]),
    a("git_delete", &[c('D')], &["git branches", "git stash"]),
    a("git_merge", &[c('M')], &["git branches"]),
    a("git_rename", &[c('R')], &["git branches"]),
    a("git_pop", &[c('g')], &["git stash"]),
    a("git_amend", &[c('A')], &["git log"]),
    a("git_range", &[c('v')], &["git lines"]),
];

/// Every `[board.keys]` action (the board's task list).
pub const BOARD_ACTIONS: &[Action] = &[
    a("down", &[c('j'), DOWN], &["board"]),
    a("up", &[c('k'), UP], &["board"]),
    a("first", &[c('g'), K::Code(KeyCode::Home)], &["board"]),
    a("last", &[c('G'), K::Code(KeyCode::End)], &["board"]),
    a("jump", &[ENTER], &["board"]),
    a("diff", &[c('d')], &["board"]),
    a("files", &[c('f')], &["board"]),
    a("diffs", &[c('D')], &["board"]),
    a("import_issues", &[c('I')], &["board"]),
    a("retry", &[c('r')], &["board"]),
    a("revert", &[c('R')], &["board"]),
    a("block", &[c('b')], &["board"]),
    a("links", &[c('l')], &["board"]),
    a("memory", &[c('m')], &["board"]),
    a("peers", &[c('p')], &["board"]),
    a("prev_agent", &[c('[')], &["board"]),
    a("next_agent", &[c(']')], &["board"]),
    a("add_agent", &[c('a')], &["board"]),
    a("stop_agent", &[c('x')], &["board"]),
    a("rename_agent", &[c('n')], &["board"]),
    a("layout", &[c('y')], &["board"]),
    a("hide_pane", &[c('h')], &["board"]),
    a("agent_menu", &[c('o')], &["board"]),
    a("dismiss_summary", &[c('s')], &["board"]),
    a("help", &[c('?')], &["board"]),
    a("quit", &[c('q')], &["board"]),
];

impl K {
    /// The key of a pressed event (shift folds into the character).
    pub fn of(ev: KeyEvent) -> Option<K> {
        let m = ev.modifiers - KeyModifiers::SHIFT;
        match ev.code {
            KeyCode::Char(ch) if m.is_empty() => Some(K::Ch(ch)),
            KeyCode::Char(ch) if m == KeyModifiers::CONTROL => {
                Some(K::Ctrl(ch.to_ascii_lowercase()))
            }
            KeyCode::Char(_) => None,
            code if m.is_empty() => Some(K::Code(code)),
            _ => None,
        }
    }

    /// How hint bars and help write the key.
    pub fn display(self) -> String {
        match self {
            K::Ch(' ') => "Space".into(),
            K::Ch(ch) => ch.to_string(),
            K::Ctrl(ch) => format!("Ctrl-{}", ch.to_ascii_uppercase()),
            K::Code(code) => match code {
                KeyCode::Enter => "⏎".into(),
                KeyCode::Esc => "Esc".into(),
                KeyCode::Tab => "Tab".into(),
                KeyCode::Up => "↑".into(),
                KeyCode::Down => "↓".into(),
                KeyCode::Left => "←".into(),
                KeyCode::Right => "→".into(),
                KeyCode::PageUp => "PgUp".into(),
                KeyCode::PageDown => "PgDn".into(),
                KeyCode::Home => "Home".into(),
                KeyCode::End => "End".into(),
                KeyCode::Backspace => "Backspace".into(),
                KeyCode::Delete => "Del".into(),
                KeyCode::F(n) => format!("F{n}"),
                other => format!("{other:?}"),
            },
        }
    }

    /// Whether a hint label token names this key.
    fn named_by(self, tok: &str) -> bool {
        if tok == self.display() {
            return true;
        }
        match self {
            K::Ch(' ') => tok.eq_ignore_ascii_case("space"),
            K::Ctrl(ch) => {
                let t = tok.to_ascii_lowercase();
                t == format!("ctrl-{ch}") || t == format!("ctrl+{ch}")
            }
            K::Code(KeyCode::Enter) => tok.eq_ignore_ascii_case("enter"),
            _ => false,
        }
    }

    /// Parse a config key: one character (`R`, `?`), `ctrl+x`, or a name
    /// (`enter`, `esc`, `tab`, `space`, `up`, `down`, `left`, `right`,
    /// `pgup`, `pgdn`, `home`, `end`, `backspace`, `delete`, `f1`…`f12`).
    pub fn parse(s: &str) -> Option<K> {
        let mut chars = s.chars();
        if let (Some(ch), None) = (chars.next(), chars.next()) {
            return Some(K::Ch(ch));
        }
        let l = s.to_ascii_lowercase();
        if let Some(rest) = l.strip_prefix("ctrl+").or_else(|| l.strip_prefix("ctrl-")) {
            let mut r = rest.chars();
            return match (r.next(), r.next()) {
                (Some(ch), None) => Some(K::Ctrl(ch)),
                _ => None,
            };
        }
        let code = match l.as_str() {
            "enter" | "return" => KeyCode::Enter,
            "esc" | "escape" => KeyCode::Esc,
            "tab" => KeyCode::Tab,
            "space" => return Some(SPACE),
            "up" => KeyCode::Up,
            "down" => KeyCode::Down,
            "left" => KeyCode::Left,
            "right" => KeyCode::Right,
            "pgup" | "pageup" => KeyCode::PageUp,
            "pgdn" | "pagedown" => KeyCode::PageDown,
            "home" => KeyCode::Home,
            "end" => KeyCode::End,
            "backspace" => KeyCode::Backspace,
            "delete" | "del" => KeyCode::Delete,
            f if f.starts_with('f') => {
                let n: u8 = f[1..].parse().ok().filter(|n| (1..=12).contains(n))?;
                KeyCode::F(n)
            }
            _ => return None,
        };
        Some(K::Code(code))
    }
}

/// The effective bindings of one section (`board` or `viewer`): the
/// actions, the overrides that survived validation and what was wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keymap {
    pub section: &'static str,
    pub actions: &'static [Action],
    over: Vec<(&'static str, Vec<K>)>,
    /// Unknown actions, bad keys and conflicts, one line each (`jonggrang
    /// doctor` shows them); the entries they name are ignored.
    pub problems: Vec<String>,
}

impl Keymap {
    /// Today's defaults.
    pub const fn defaults(section: &'static str, actions: &'static [Action]) -> Keymap {
        Keymap {
            section,
            actions,
            over: Vec::new(),
            problems: Vec::new(),
        }
    }

    /// The bindings from a parsed `[<section>.keys]` table (None: defaults).
    pub fn from_table(
        section: &'static str,
        actions: &'static [Action],
        table: Option<&toml::Table>,
    ) -> Keymap {
        let mut m = Keymap::defaults(section, actions);
        let Some(table) = table else { return m };
        for (name, value) in table {
            let Some(act) = actions.iter().find(|x| x.name == name) else {
                m.problems
                    .push(format!("[{section}.keys] unknown action `{name}`; ignored"));
                continue;
            };
            let raw: Vec<&toml::Value> = match value {
                toml::Value::Array(v) => v.iter().collect(),
                v => vec![v],
            };
            let mut keys = vec![];
            let mut ok = !raw.is_empty();
            for v in raw {
                match v.as_str().and_then(K::parse) {
                    Some(k) => keys.push(k),
                    None => {
                        m.problems
                            .push(format!("[{section}.keys] {name} = {v}: not a key; ignored"));
                        ok = false;
                    }
                }
            }
            if ok {
                m.over.push((act.name, keys));
            }
        }
        m.drop_conflicts();
        m
    }

    /// Parse a whole candi config text: its `[<section>.keys]` table.
    pub fn from_config(section: &'static str, actions: &'static [Action], text: &str) -> Keymap {
        match text.parse::<toml::Table>() {
            Ok(doc) => {
                let t = doc
                    .get(section)
                    .and_then(|s| s.get("keys"))
                    .and_then(|k| k.as_table());
                let bad = doc
                    .get(section)
                    .is_some_and(|s| s.get("keys").is_some_and(|k| k.as_table().is_none()));
                let mut m = Keymap::from_table(section, actions, t);
                if bad {
                    m.problems
                        .push(format!("[{section}.keys] is not a table; ignored"));
                }
                m
            }
            // candi reports a broken config file itself.
            Err(_) => Keymap::defaults(section, actions),
        }
    }

    fn overridden(&self, name: &str) -> Option<&[K]> {
        self.over
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, k)| k.as_slice())
    }

    /// The keys an action takes now.
    pub fn keys(&self, act: &Action) -> Vec<K> {
        self.overridden(act.name)
            .map_or_else(|| act.keys.to_vec(), <[K]>::to_vec)
    }

    /// Whether any key was rebound.
    pub fn is_default(&self) -> bool {
        self.over.is_empty()
    }

    /// The rebound actions, for doctor.
    pub fn rebinds(&self) -> usize {
        self.over.len()
    }

    fn in_table<'a>(&self, table: &'a str) -> impl Iterator<Item = &'static Action> + 'a {
        let all: &'static [Action] = self.actions;
        all.iter().filter(move |x| x.tables.contains(&table))
    }

    /// Two actions of one screen on the same key: report it and drop the
    /// overrides involved, until none is left (defaults never conflict).
    fn drop_conflicts(&mut self) {
        loop {
            let mut tables: Vec<&str> = self
                .actions
                .iter()
                .flat_map(|x| x.tables.iter().copied())
                .collect();
            tables.sort_unstable();
            tables.dedup();
            let mut bad: Vec<&'static str> = vec![];
            for t in tables {
                let acts: Vec<&'static Action> = self.in_table(t).collect();
                for (i, x) in acts.iter().enumerate() {
                    for y in &acts[i + 1..] {
                        let kx = self.keys(x);
                        let Some(k) = self.keys(y).into_iter().find(|k| kx.contains(k)) else {
                            continue;
                        };
                        let involved: Vec<&'static str> = [x.name, y.name]
                            .into_iter()
                            .filter(|n| self.overridden(n).is_some())
                            .collect();
                        let msg = format!(
                            "[{}.keys] `{}` would take both {} and {}; keeping the default of {}",
                            self.section,
                            k.display(),
                            x.name,
                            y.name,
                            involved.join(" and ")
                        );
                        if !self.problems.contains(&msg) {
                            self.problems.push(msg);
                        }
                        bad.extend(involved);
                    }
                }
            }
            if bad.is_empty() {
                return;
            }
            self.over.retain(|(n, _)| !bad.contains(n));
        }
    }

    /// The key event `table`'s handler should see for `ev`: a rebound key
    /// becomes its action's default, a default key moved away is swallowed
    /// (None), anything else passes unchanged.
    pub fn remap(&self, table: &str, ev: KeyEvent) -> Option<KeyEvent> {
        if self.over.is_empty() {
            return Some(ev);
        }
        let Some(k) = K::of(ev) else { return Some(ev) };
        for x in self.in_table(table) {
            if self.overridden(x.name).is_some_and(|o| o.contains(&k)) {
                return Some(x.keys[0].event());
            }
        }
        for x in self.in_table(table) {
            if self.overridden(x.name).is_some() && x.keys.contains(&k) {
                return None;
            }
        }
        Some(ev)
    }

    /// `label` with the keys of rebound actions of `table` replaced: each
    /// token (split at `/` and spaces) that names a default key of a rebound
    /// action becomes its new keys; `only`: just actions sharing these keys.
    pub fn relabel(&self, table: &str, label: &'static str, only: Option<&[K]>) -> &'static str {
        if self.over.is_empty() {
            return label;
        }
        let label_s = if label == "1-5" && TAB_NAMES.iter().any(|n| self.overridden(n).is_some()) {
            "1 2 3 4 5"
        } else {
            label
        };
        let acts: Vec<&Action> = self
            .in_table(table)
            .filter(|x| self.overridden(x.name).is_some())
            .filter(|x| only.is_none_or(|ks| x.keys.iter().any(|k| ks.contains(k))))
            .collect();
        if acts.is_empty() {
            return label;
        }
        // Tokens with the separator run before each.
        let mut parts: Vec<(String, String)> = vec![];
        let mut sep = String::new();
        let mut tok = String::new();
        for ch in label_s.chars() {
            // A lone `/` (the search key) is a token, not a separator.
            if (ch == '/' && label_s != "/") || ch == ' ' {
                if !tok.is_empty() {
                    parts.push((std::mem::take(&mut sep), std::mem::take(&mut tok)));
                }
                sep.push(ch);
            } else {
                tok.push(ch);
            }
        }
        if !tok.is_empty() {
            parts.push((sep, tok));
        }
        let mut done: Vec<&str> = vec![];
        let mut out: Vec<(String, String)> = vec![];
        for (sep, tok) in parts {
            match acts
                .iter()
                .find(|x| x.keys.iter().any(|k| k.named_by(&tok)))
            {
                Some(x) if done.contains(&x.name) => {}
                Some(x) => {
                    done.push(x.name);
                    let new: Vec<String> = self.keys(x).iter().map(|k| k.display()).collect();
                    out.push((sep, new.join("/")));
                }
                None => out.push((sep, tok)),
            }
        }
        let mut s = String::new();
        for (i, (sep, tok)) in out.into_iter().enumerate() {
            if i > 0 {
                s.push_str(if sep.is_empty() { "/" } else { &sep });
            }
            s.push_str(&tok);
        }
        if s == label {
            return label;
        }
        leak(s)
    }

    /// A hint with its key relabelled.
    pub fn hint(&self, table: &str, h: Hint) -> Hint {
        (self.relabel(table, h.0, None), h.1, h.2)
    }
}

const TAB_NAMES: &[&str] = &[
    "tab_files",
    "tab_uncommitted",
    "tab_git",
    "tab_changes",
    "tab_issues",
];

/// Labels live as long as the program; each distinct one is leaked once.
fn leak(s: String) -> &'static str {
    use std::collections::HashSet;
    use std::sync::Mutex;
    static SEEN: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut g = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let set = g.get_or_insert_with(HashSet::new);
    if let Some(x) = set.get(s.as_str()) {
        return x;
    }
    let x: &'static str = Box::leak(s.into_boxed_str());
    set.insert(x);
    x
}

/// Both sections of a config file.
pub fn load(path: &std::path::Path) -> (Keymap, Keymap) {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    (
        Keymap::from_config("board", BOARD_ACTIONS, &text),
        Keymap::from_config("viewer", VIEWER_ACTIONS, &text),
    )
}

static PATH: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
static MAPS: std::sync::OnceLock<(Keymap, Keymap)> = std::sync::OnceLock::new();
static DEFAULT_BOARD: Keymap = Keymap::defaults("board", BOARD_ACTIONS);
static DEFAULT_VIEWER: Keymap = Keymap::defaults("viewer", VIEWER_ACTIONS);

thread_local! {
    static THREAD: std::cell::Cell<Option<(&'static Keymap, &'static Keymap)>> =
        const { std::cell::Cell::new(None) };
}

/// Where the keys come from (the candi config). Without it (tests, other
/// embedders) every key is the default. Read on first use.
pub fn set_config_path(path: std::path::PathBuf) {
    let _ = PATH.set(path);
}

/// Use these bindings on this thread only (tests).
pub fn set_thread_keymaps(board: Keymap, viewer: Keymap) {
    let b: &'static Keymap = Box::leak(Box::new(board));
    let v: &'static Keymap = Box::leak(Box::new(viewer));
    THREAD.with(|t| t.set(Some((b, v))));
}

fn maps() -> (&'static Keymap, &'static Keymap) {
    if let Some(m) = THREAD.with(|t| t.get()) {
        return m;
    }
    match PATH.get() {
        Some(p) => {
            let m = MAPS.get_or_init(|| load(p));
            (&m.0, &m.1)
        }
        None => (&DEFAULT_BOARD, &DEFAULT_VIEWER),
    }
}

/// The board's effective bindings.
pub fn board() -> &'static Keymap {
    maps().0
}

/// The viewer's effective bindings.
pub fn viewer() -> &'static Keymap {
    maps().1
}

/// Every viewer binding table with its name (the names [`Action::tables`] use).
pub fn tables() -> Vec<(&'static str, &'static [Bind])> {
    use crate::diffview::{JUMP_KEYS, KEYS};
    use crate::draw;
    use crate::review::{EDIT_KEYS, MENU_KEYS, QUEUE_KEYS, REVIEW_KEYS, SEL_KEYS};
    let mut v: Vec<(&'static str, &'static [Bind])> = vec![
        ("global", draw::GLOBAL_KEYS),
        ("tree", draw::TREE_KEYS),
        ("diffs list", draw::DIFFS_LIST_KEYS),
        ("view", draw::VIEW_KEYS),
        ("markdown", draw::MD_KEYS),
        ("diff", draw::DIFF_KEYS),
        ("uncommitted diff", draw::UNCOMMITTED_DIFF_KEYS),
        ("commits", draw::COMMITS_LIST_KEYS),
        ("commit diff", draw::COMMIT_DIFF_KEYS),
        ("issues", crate::issuesview::ISSUES_LIST_KEYS),
        ("issue", crate::issuesview::ISSUE_KEYS),
        ("issues input", crate::issuesview::ISSUES_INPUT_KEYS),
        ("diffview", KEYS),
        ("jump", JUMP_KEYS),
        ("select", SEL_KEYS),
        ("file select", crate::filesel::FILE_SEL_KEYS),
        ("edit", EDIT_KEYS),
        ("menu", MENU_KEYS),
        ("review", REVIEW_KEYS),
        ("queue", QUEUE_KEYS),
    ];
    v.extend(crate::gitdraw::TABLES.iter().copied());
    v
}

/// The name of a binding table (by content: every table differs).
pub fn table_name(t: &[Bind]) -> Option<&'static str> {
    tables().into_iter().find(|(_, x)| *x == t).map(|(n, _)| n)
}

/// The table whose keys the viewer takes now; None while typing text, in a
/// modal or help, where nothing is remapped.
pub fn active_table(app: &crate::app::App) -> Option<&'static [Bind]> {
    use crate::app::Mode;
    if app.mode == Mode::Git {
        return Some(crate::gitdraw::git_keys(app));
    }
    if app.help || app.input.is_some() {
        return None;
    }
    if app.mode == Mode::Issues && (app.issues.input.is_some() || app.issues.confirm.is_some()) {
        return None;
    }
    if app.dv.as_ref().is_some_and(|d| d.captures_keys()) || app.fsel_captures() {
        return None;
    }
    Some(crate::draw::screen_keys(app))
}

/// `ev` as the viewer's current screen should see it (see [`Keymap::remap`]).
pub fn remap_app(app: &crate::app::App, ev: KeyEvent) -> Option<KeyEvent> {
    let m = viewer();
    if m.is_default() {
        return Some(ev);
    }
    match active_table(app).and_then(table_name) {
        Some(t) => m.remap(t, ev),
        None => Some(ev),
    }
}
