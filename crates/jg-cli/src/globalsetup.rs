//! `jonggrang setup`: create or update the global team config
//! (`$XDG_CONFIG_HOME/jonggrang/jonggrang.yaml`, see [`team::global_path`]).
//!
//! Interactive on a terminal (questions with defaults, the YAML shown before
//! writing); otherwise driven by flags. It writes the simple team shape: one
//! agents tab `team` (layout, board beside the agents or in its own tab),
//! optional `files` and `git` tabs, the lead and optional starter workers.
//! Only that file is ever written.
use crate::task::print_json;
use crate::team::{self, AgentSpec, TabKind, TabSpec, Team, DEFAULT_MAX_AGENTS, DEFAULT_TAB};
use anyhow::{bail, Context};
use clap::Args;
use jg_proto::Role;
use jg_runtime::layout::{Board, Preset};
use serde_json::json;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

#[derive(Args, Default)]
pub struct SetupArgs {
    /// Lead harness: claude | pi.
    #[arg(long)]
    pub lead: Option<String>,
    /// The most agents a team may have, the lead included.
    #[arg(long, value_name = "N")]
    pub max_agents: Option<usize>,
    /// Team tab layout: rows | columns | grid | main-top | main-left.
    #[arg(long)]
    pub layout: Option<String>,
    /// Board: right | bottom | tab (a full-size tab of its own).
    #[arg(long)]
    pub board: Option<String>,
    /// No `files` tab.
    #[arg(long)]
    pub no_files: bool,
    /// No `git` tab.
    #[arg(long)]
    pub no_git: bool,
    /// A starter worker (claude | pi); repeat for more. Default: none, the
    /// lead adds workers itself.
    #[arg(long = "worker", value_name = "HARNESS")]
    pub workers: Vec<String>,
    /// `reuse_gone: false`: `agent add` always adds a new agent instead of
    /// restarting a gone one of the same role and harness.
    #[arg(long)]
    pub no_reuse_gone: bool,
    /// Write without asking (no questions, even on a terminal).
    #[arg(long, short = 'y')]
    pub yes: bool,
    /// Print the YAML and write nothing.
    #[arg(long)]
    pub print: bool,
}

/// What setup asks for.
#[derive(Debug, Clone, PartialEq)]
pub struct Answers {
    pub lead: String,
    pub max_agents: usize,
    pub layout: Preset,
    pub board: Board,
    /// The board TUI in its own full-size tab (`kind: board`), not beside
    /// the agents. `board` is then unused.
    pub board_tab: bool,
    pub files: bool,
    pub git: bool,
    pub workers: Vec<String>,
    /// Top-level `reuse_gone` (default true): kept from an existing team,
    /// `--no-reuse-gone` turns it off.
    pub reuse_gone: bool,
}

impl Default for Answers {
    fn default() -> Self {
        Answers {
            lead: "claude".into(),
            max_agents: DEFAULT_MAX_AGENTS,
            layout: Preset::MainTop,
            board: Board::Right,
            board_tab: false,
            files: true,
            git: true,
            workers: vec![],
            reuse_gone: true,
        }
    }
}

fn harnesses() -> &'static [&'static str] {
    jg_hook::harness::KINDS
}

fn harness(s: &str) -> anyhow::Result<String> {
    let h = s.trim().to_lowercase();
    if !harnesses().contains(&h.as_str()) {
        bail!("unknown harness {s:?}: use {}", jg_hook::harness::or_list());
    }
    Ok(h)
}

fn preset(s: &str) -> anyhow::Result<Preset> {
    s.trim().parse::<Preset>().map_err(anyhow::Error::msg)
}

/// `right` | `bottom` place the board on the agents tab; `tab` (also
/// `own`) gives it a full-size tab of its own.
fn board_choice(s: &str) -> anyhow::Result<(Board, bool)> {
    match s.trim().to_lowercase().as_str() {
        "tab" | "own" | "own-tab" => Ok((Board::Right, true)),
        other => {
            let b = other.parse::<Board>().map_err(anyhow::Error::msg)?;
            if b == Board::None {
                bail!("use right, bottom or tab (tab: the board in its own full-size tab)");
            }
            Ok((b, false))
        }
    }
}

impl Answers {
    /// Prefill from an existing team: its lead, the agents tab new agents
    /// join ([`Team::agents_tab`]: the board's agents tab, else the first
    /// one when the board has its own tab), files/git tabs and the other
    /// agents' harnesses.
    pub fn from_team(t: &Team) -> Answers {
        let own = t.tabs.iter().any(|x| x.kind == TabKind::Board);
        let tab = t.agents_tab();
        Answers {
            lead: t
                .agents
                .iter()
                .find(|a| a.role() == Role::Lead)
                .map(|a| a.harness.clone())
                .unwrap_or_else(|| "claude".into()),
            max_agents: t.max_agents,
            layout: tab.map(|x| x.layout).unwrap_or(Preset::MainTop),
            board: if own {
                Board::Right
            } else {
                tab.map(|x| x.board).unwrap_or(Board::Right)
            },
            board_tab: own,
            files: t.tabs.iter().any(|x| x.kind == TabKind::Files),
            git: t.tabs.iter().any(|x| x.kind == TabKind::Git),
            workers: t
                .agents
                .iter()
                .filter(|a| a.role() != Role::Lead)
                .map(|a| a.harness.clone())
                .collect(),
            reuse_gone: t.reuse_gone,
        }
    }

    /// Flags override.
    pub fn apply(&mut self, a: &SetupArgs) -> anyhow::Result<()> {
        if let Some(l) = &a.lead {
            self.lead = harness(l)?;
        }
        if let Some(n) = a.max_agents {
            self.max_agents = n;
        }
        if let Some(l) = &a.layout {
            self.layout = preset(l)?;
        }
        if let Some(b) = &a.board {
            let (board, own) = board_choice(b)?;
            self.board = board;
            self.board_tab = own;
        }
        if a.no_files {
            self.files = false;
        }
        if a.no_git {
            self.git = false;
        }
        if a.no_reuse_gone {
            self.reuse_gone = false;
        }
        if !a.workers.is_empty() {
            self.workers = a
                .workers
                .iter()
                .map(|w| harness(w))
                .collect::<anyhow::Result<_>>()?;
        }
        Ok(())
    }

    pub fn to_team(&self) -> Team {
        let mut tabs = vec![TabSpec {
            name: DEFAULT_TAB.into(),
            layout: self.layout,
            board: if self.board_tab {
                Board::None
            } else {
                self.board
            },
            kind: TabKind::Agents,
        }];
        if self.board_tab {
            tabs.push(TabSpec {
                name: "board".into(),
                layout: Preset::MainTop,
                board: Board::None,
                kind: TabKind::Board,
            });
        }
        if self.files {
            tabs.push(TabSpec {
                name: "files".into(),
                layout: Preset::MainTop,
                board: Board::None,
                kind: TabKind::Files,
            });
        }
        if self.git {
            tabs.push(TabSpec {
                name: "git".into(),
                layout: Preset::MainTop,
                board: Board::None,
                kind: TabKind::Git,
            });
        }
        let mut agents = vec![AgentSpec {
            name: "lead".into(),
            role: "lead".into(),
            harness: self.lead.clone(),
            tab: DEFAULT_TAB.into(),
            model: None,
            effort: None,
            profile: None,
        }];
        for (i, w) in self.workers.iter().enumerate() {
            agents.push(AgentSpec {
                name: format!("worker-{}", i + 1),
                role: "worker".into(),
                harness: w.clone(),
                tab: DEFAULT_TAB.into(),
                model: None,
                effort: None,
                profile: None,
            });
        }
        Team {
            max_agents: self.max_agents,
            tabs,
            agents,
            autoscale: Default::default(),
            automations: Default::default(),
            reuse_gone: self.reuse_gone,
            env_passthrough: Vec::new(),
            profiles: Default::default(),
        }
    }

    /// The file as written: a short header, then the team. Validated with
    /// the same rules `up` uses.
    pub fn yaml(&self) -> anyhow::Result<String> {
        let body = serde_yaml::to_string(&self.to_team())?;
        let src = format!(
            "# jonggrang global team: what `jonggrang up` starts in a project\n\
             # without its own jonggrang.yaml (with both, up asks; or pass\n\
             # --config project|global). Same format as the project file.\n\
             # Written by `jonggrang setup`; edit freely.\n{body}"
        );
        Team::parse(&src)?;
        Ok(src)
    }
}

/// Ask one question on `out`, read the answer from `inp`. Empty = default;
/// a bad answer is asked again; end of input takes the default.
fn ask<T>(
    inp: &mut impl BufRead,
    out: &mut impl Write,
    q: &str,
    default: &str,
    parse: impl Fn(&str) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    loop {
        write!(out, "{q} [{default}]: ")?;
        out.flush()?;
        let mut line = String::new();
        let n = inp.read_line(&mut line)?;
        let a = line.trim();
        if n == 0 || a.is_empty() {
            return parse(default);
        }
        match parse(a) {
            Ok(v) => return Ok(v),
            Err(e) => writeln!(out, "  {e}")?,
        }
    }
}

fn yes_no(s: &str) -> anyhow::Result<bool> {
    match s.trim().to_lowercase().as_str() {
        "y" | "yes" => Ok(true),
        "n" | "no" => Ok(false),
        _ => bail!("answer y or n"),
    }
}

fn yn(b: bool) -> &'static str {
    if b {
        "y"
    } else {
        "n"
    }
}

/// The questions, prefilled from `d`.
pub fn interview(
    inp: &mut impl BufRead,
    out: &mut impl Write,
    d: &Answers,
) -> anyhow::Result<Answers> {
    let lead_q = format!("Lead harness ({})", harnesses().join("/"));
    let lead = ask(inp, out, &lead_q, &d.lead, harness)?;
    let max_agents = ask(
        inp,
        out,
        "Most agents in a team, the lead included",
        &d.max_agents.to_string(),
        |s| {
            let n: usize = s.trim().parse().context("a number, at least 1")?;
            if n == 0 {
                bail!("at least 1");
            }
            Ok(n)
        },
    )?;
    let layout = ask(
        inp,
        out,
        "Team tab layout (rows/columns/grid/main-top/main-left)",
        &d.layout.to_string(),
        preset,
    )?;
    let (board, board_tab) = ask(
        inp,
        out,
        "Board (right/bottom/tab \u{2014} tab is its own full-size tab)",
        &if d.board_tab {
            "tab".to_string()
        } else {
            d.board.to_string()
        },
        board_choice,
    )?;
    let files = ask(inp, out, "Add a files tab (y/n)", yn(d.files), yes_no)?;
    let git = ask(inp, out, "Add a git tab (y/n)", yn(d.git), yes_no)?;
    let workers = ask(
        inp,
        out,
        &format!(
            "Starter workers, comma separated ({}; none = the lead adds them)",
            harnesses().join(",")
        ),
        &if d.workers.is_empty() {
            "none".to_string()
        } else {
            d.workers.join(",")
        },
        |s| {
            let s = s.trim();
            if s.is_empty() || s == "none" || s == "-" {
                return Ok(vec![]);
            }
            s.split(',').map(harness).collect()
        },
    )?;
    let a = Answers {
        lead,
        max_agents,
        layout,
        board,
        board_tab,
        files,
        git,
        workers,
        reuse_gone: d.reuse_gone,
    };
    Ok(a)
}

/// keep / edit / overwrite an existing file.
#[derive(Debug, PartialEq)]
pub enum Existing {
    Keep,
    Edit,
    Overwrite,
}

fn existing_choice(inp: &mut impl BufRead, out: &mut impl Write) -> anyhow::Result<Existing> {
    ask(
        inp,
        out,
        "Keep it, edit it, or overwrite with new answers? (keep/edit/overwrite)",
        "keep",
        |s| match s.trim().to_lowercase().as_str() {
            "k" | "keep" => Ok(Existing::Keep),
            "e" | "edit" => Ok(Existing::Edit),
            "o" | "overwrite" => Ok(Existing::Overwrite),
            _ => bail!("answer keep, edit or overwrite"),
        },
    )
}

/// Write `src` to `path` atomically: a temp file beside it, then rename.
fn write_atomic(path: &Path, src: &str) -> anyhow::Result<()> {
    let dir = path.parent().context("config path has no parent")?;
    std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    let tmp = dir.join(format!(".{}.tmp.{}", team::TEAM_FILE, std::process::id()));
    std::fs::write(&tmp, src).with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| {
        let _ = std::fs::remove_file(&tmp);
        format!("rename to {}", path.display())
    })
}

/// The interactive run: existing file → keep/edit/overwrite; questions;
/// show the YAML; confirm. `None` = write nothing.
fn interactive(
    inp: &mut impl BufRead,
    out: &mut impl Write,
    path: &Path,
    existing: Option<&str>,
    flags: &SetupArgs,
) -> anyhow::Result<Option<String>> {
    let mut defaults = Answers::default();
    if let Some(src) = existing {
        writeln!(out, "{} exists:\n", path.display())?;
        for l in src.lines() {
            writeln!(out, "  {l}")?;
        }
        writeln!(out)?;
        match existing_choice(inp, out)? {
            Existing::Keep => {
                writeln!(out, "kept {}", path.display())?;
                return Ok(None);
            }
            Existing::Edit => {
                defaults = Answers::from_team(&Team::parse(src).with_context(|| {
                    format!("{} does not parse; choose overwrite", path.display())
                })?)
            }
            Existing::Overwrite => {}
        }
    }
    defaults.apply(flags)?;
    loop {
        let a = interview(inp, out, &defaults)?;
        match a.yaml() {
            Ok(src) => {
                writeln!(out, "\n{src}")?;
                let go = ask(
                    inp,
                    out,
                    &format!("Write {}? (y/n)", path.display()),
                    "y",
                    yes_no,
                )?;
                return Ok(go.then_some(src));
            }
            Err(e) => {
                writeln!(out, "  {e:#}\n  (answer again)")?;
                defaults = a;
            }
        }
    }
}

pub fn run(a: SetupArgs, json: bool) -> anyhow::Result<i32> {
    let path: PathBuf = team::global_path()
        .context("neither $XDG_CONFIG_HOME nor $HOME is set: no place for the global config")?;
    let existing = match std::fs::read_to_string(&path) {
        Ok(s) => Some(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e).with_context(|| format!("read {}", path.display())),
    };
    let tty = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    if tty && !a.yes && !a.print && !json {
        let stdin = std::io::stdin();
        let mut inp = stdin.lock();
        let mut out = std::io::stderr();
        return match interactive(&mut inp, &mut out, &path, existing.as_deref(), &a)? {
            Some(src) => {
                write_atomic(&path, &src)?;
                eprintln!("wrote {}", path.display());
                Ok(0)
            }
            None => Ok(0),
        };
    }
    // Flags over the existing file (or the defaults).
    let mut answers = match existing.as_deref().map(Team::parse) {
        Some(Ok(t)) => Answers::from_team(&t),
        Some(Err(e)) if a.yes && !a.print => {
            eprintln!(
                "note: {} does not parse ({e:#}); overwriting",
                path.display()
            );
            Answers::default()
        }
        Some(Err(e)) => return Err(e).with_context(|| format!("in {}", path.display())),
        None => Answers::default(),
    };
    answers.apply(&a)?;
    let src = answers.yaml()?;
    let write = a.yes && !a.print;
    if write {
        write_atomic(&path, &src)?;
    }
    if json {
        print_json(&json!({"path": path, "written": write, "team": answers.to_team()}));
    } else if write {
        println!("wrote {}", path.display());
    } else {
        print!("{src}");
        if !a.print {
            eprintln!(
                "(not written: no terminal; pass --yes to write {})",
                path.display()
            );
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(s: &str) -> std::io::Cursor<Vec<u8>> {
        std::io::Cursor::new(s.as_bytes().to_vec())
    }

    #[test]
    fn defaults_are_the_lead_alone() {
        let mut out = Vec::new();
        let a = interview(&mut feed(""), &mut out, &Answers::default()).unwrap();
        assert_eq!(a, Answers::default());
        let t = Team::parse(&a.yaml().unwrap()).unwrap();
        assert_eq!(t, Team::default_team());
    }

    #[test]
    fn answers_are_parsed_and_bad_ones_asked_again() {
        let mut out = Vec::new();
        let a = interview(
            &mut feed("nosuch\npi\n0\n4\ngrid\nleft\nbottom\nn\ny\npi,claude\n"),
            &mut out,
            &Answers::default(),
        )
        .unwrap();
        assert_eq!(
            a,
            Answers {
                lead: "pi".into(),
                max_agents: 4,
                layout: Preset::Grid,
                board: Board::Bottom,
                board_tab: false,
                files: false,
                git: true,
                workers: vec!["pi".into(), "claude".into()],
                reuse_gone: true,
            }
        );
        let out = String::from_utf8(out).unwrap();
        assert!(out.contains("unknown harness \"nosuch\""), "{out}");
        assert!(out.contains("at least 1"), "{out}");
        // Round trip through the file.
        let t = Team::parse(&a.yaml().unwrap()).unwrap();
        assert_eq!(Answers::from_team(&t), a);
    }

    #[test]
    fn reuse_gone_is_kept_and_only_written_when_off() {
        let on = Answers::default().yaml().unwrap();
        assert!(!on.contains("reuse_gone"), "{on}");
        assert!(Team::parse(&on).unwrap().reuse_gone);
        let mut a = Answers::default();
        a.apply(&SetupArgs {
            no_reuse_gone: true,
            ..SetupArgs::default()
        })
        .unwrap();
        let off = a.yaml().unwrap();
        assert!(off.contains("reuse_gone: false"), "{off}");
        let t = Team::parse(&off).unwrap();
        assert!(!t.reuse_gone);
        assert!(!Answers::from_team(&t).reuse_gone, "edit keeps it off");
    }

    #[test]
    fn existing_file_keep_and_edit_prefill() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("jonggrang.yaml");
        let old = Answers {
            lead: "pi".into(),
            max_agents: 3,
            ..Answers::default()
        }
        .yaml()
        .unwrap();
        let flags = SetupArgs::default();
        let mut out = Vec::new();
        assert_eq!(
            interactive(&mut feed("\n"), &mut out, &p, Some(&old), &flags).unwrap(),
            None,
            "keep is the default"
        );
        // edit: every question defaults to the file; confirm.
        let src = interactive(
            &mut feed("edit\n\n\n\n\n\n\n\ny\n"),
            &mut out,
            &p,
            Some(&old),
            &flags,
        )
        .unwrap()
        .unwrap();
        assert_eq!(src, old);
        // overwrite: built-in defaults; declining writes nothing.
        let r = interactive(
            &mut feed("o\n\n\n\n\n\n\n\nn\n"),
            &mut out,
            &p,
            Some(&old),
            &flags,
        )
        .unwrap();
        assert_eq!(r, None);
        // A max below the starter workers is refused and asked again.
        let src = interactive(
            &mut feed("\n1\n\n\n\n\nclaude\n\n2\n\n\n\n\n\ny\n"),
            &mut out,
            &p,
            None,
            &flags,
        )
        .unwrap()
        .unwrap();
        assert!(src.contains("max_agents: 2"), "{src}");
        let out = String::from_utf8(out).unwrap();
        assert!(out.contains("answer again"), "{out}");
    }

    #[test]
    fn the_board_can_have_its_own_tab() {
        let mut out = Vec::new();
        let a = interview(
            &mut feed("\n\n\ntab\n\n\n\n"),
            &mut out,
            &Answers::default(),
        )
        .unwrap();
        assert!(a.board_tab);
        let t = Team::parse(&a.yaml().unwrap()).unwrap();
        assert!(t
            .tabs
            .iter()
            .any(|x| x.kind == TabKind::Board && x.name == "board" && x.board == Board::None));
        assert_eq!(
            t.agents_tab().map(|x| (x.name.as_str(), x.board)),
            Some(("team", Board::None))
        );
        let back = Answers::from_team(&t);
        assert!(back.board_tab);
        assert_eq!(back.to_team(), a.to_team());

        let mut d = Answers::default();
        d.apply(&SetupArgs {
            board: Some("own".into()),
            ..SetupArgs::default()
        })
        .unwrap();
        assert!(d.board_tab);
        d.apply(&SetupArgs {
            board: Some("bottom".into()),
            ..SetupArgs::default()
        })
        .unwrap();
        assert!(!d.board_tab && d.board == Board::Bottom);
        assert!(board_choice("none").is_err());
    }
}
