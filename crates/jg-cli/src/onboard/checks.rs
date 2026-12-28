//! Step 1 of `jonggrang onboard`: what this machine has. A structured
//! [`Report`] of the required and recommended tools, every harness in the
//! registry (installed? where, which version, supported, how to install,
//! its candi integration), the global team file and the `jonggrang` binary.
//!
//! Everything the machine is asked goes through a [`Probe`], so tests run on
//! a fake environment ([`System`] is the real one). No UI here: the TUI step
//! and `jonggrang onboard --check` render the same [`Report`].
use crate::style::*;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What the report asks the machine. [`System`] answers for real.
pub trait Probe: Sync {
    /// The executable `cmd` resolves to on PATH.
    fn lookup(&self, cmd: &str) -> Option<PathBuf>;
    /// First line of `exe <flag>` (`--version`, `-V`), when it answers in time.
    fn version(&self, exe: &Path, flag: &str) -> Option<String>;
    /// An environment variable (non-empty).
    fn var(&self, name: &str) -> Option<String>;
    /// Whether a file exists.
    fn is_file(&self, p: &Path) -> bool;
    /// The running jonggrang binary.
    fn current_exe(&self) -> Option<PathBuf>;
    /// Stdout of `jonggrang runtime integration status` (candi's view of
    /// its per-harness integrations), `None` when it cannot be run.
    fn candi_status(&self) -> Option<String>;
}

/// The real machine.
pub struct System;

impl Probe for System {
    fn lookup(&self, cmd: &str) -> Option<PathBuf> {
        jg_hook::on_path(cmd)
    }
    fn version(&self, exe: &Path, flag: &str) -> Option<String> {
        crate::harnesscmd::version_with(exe, flag)
    }
    fn var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok().filter(|v| !v.is_empty())
    }
    fn is_file(&self, p: &Path) -> bool {
        p.is_file()
    }
    fn current_exe(&self) -> Option<PathBuf> {
        std::env::current_exe().ok()
    }
    fn candi_status(&self) -> Option<String> {
        let exe = self.current_exe()?;
        let out = std::process::Command::new(exe)
            .args(["runtime", "integration", "status"])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())?;
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

/// The official install command of each harness, keyed by registry name.
/// The one table: the TUI and `--check` both read it through [`hint`].
pub const INSTALL_HINTS: &[(&str, &str)] = &[
    ("claude", "npm i -g @anthropic-ai/claude-code"),
    ("pi", "npm i -g @mariozechner/pi-coding-agent"),
    ("codex", "npm i -g @openai/codex"),
    ("opencode", "npm i -g opencode-ai"),
    ("gemini", "npm i -g @google/gemini-cli"),
    ("qwen", "npm i -g @qwen-code/qwen-code"),
    ("copilot", "npm i -g @github/copilot"),
    ("droid", "curl -fsSL https://app.factory.ai/cli | sh"),
    ("cursor", "curl https://cursor.com/install -fsS | bash"),
    ("amp", "npm i -g @sourcegraph/amp"),
    ("kimi", "uv tool install --python 3.13 kimi-cli"),
    ("crush", "npm i -g @charmland/crush"),
    (
        "goose",
        "curl -fsSL https://github.com/block/goose/releases/download/stable/download_cli.sh | bash",
    ),
    ("omp", "bun install -g @oh-my-pi/pi-coding-agent"),
    ("kilo", "npm i -g @kilocode/cli"),
    ("letta", "npm i -g @letta-ai/letta-code"),
    ("qodercli", "curl -fsSL https://qoder.com/install | bash"),
    (
        "antigravity",
        "curl -fsSL https://antigravity.google/cli/install.sh | bash",
    ),
];

/// Install hints for the tools (not harnesses).
const TOOL_HINTS: &[(&str, &str)] = &[
    (
        "git",
        "install git from your package manager (e.g. apt install git, brew install git)",
    ),
    ("shell", "install a POSIX shell (sh, bash or zsh)"),
    ("ssh", "install OpenSSH (e.g. apt install openssh-client)"),
    (
        "node",
        "install Node.js 18+ (https://nodejs.org or your package manager)",
    ),
];

/// The install command for harness or tool `name`, if one is known.
pub fn hint(name: &str) -> Option<&'static str> {
    INSTALL_HINTS
        .iter()
        .chain(TOOL_HINTS)
        .find(|(n, _)| *n == name)
        .map(|(_, h)| *h)
}

/// How much a tool matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Need {
    /// jonggrang does not work without it.
    Required,
    /// A feature needs it (`why` says which).
    Recommended,
}

/// One tool jonggrang uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tool {
    pub name: &'static str,
    pub need: Need,
    /// What it is for.
    pub why: &'static str,
    pub path: Option<PathBuf>,
    pub version: Option<String>,
    /// Found and new enough.
    pub ok: bool,
    /// Why it is not ok (missing, too old), else `None`.
    pub problem: Option<String>,
    pub hint: Option<&'static str>,
}

/// The candi integration of one harness (its agent-state hook, which shows
/// the agent's status in candi).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Candi {
    Installed,
    Outdated,
    Missing,
    /// candi has no integration for this harness, or its status could not
    /// be read.
    Unknown,
}

/// One harness of the registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Harness {
    pub kind: &'static str,
    /// jonggrang can run it (its adapter is real).
    pub supported: bool,
    pub installed: bool,
    pub path: Option<PathBuf>,
    /// First line of `<cli> --version`.
    pub version: Option<String>,
    /// `major.minor.patch` read from [`Harness::version`].
    pub semver: Option<String>,
    pub hint: Option<&'static str>,
    pub candi: Candi,
    /// The file candi's integration lives in (what an install writes).
    pub candi_path: Option<PathBuf>,
}

/// The personal team file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Config {
    pub path: Option<PathBuf>,
    pub present: bool,
}

/// The `jonggrang` binary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Binary {
    /// `jonggrang` as PATH resolves it.
    pub on_path: Option<PathBuf>,
    /// The one running now.
    pub current: Option<PathBuf>,
    /// PATH resolves to the running binary (else a different copy, or none,
    /// is what agents and hooks would run).
    pub same: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    /// Every required tool is there.
    pub ok: bool,
    pub tools: Vec<Tool>,
    pub harnesses: Vec<Harness>,
    pub global_config: Config,
    pub binary: Binary,
    /// candi's integration status was read (else every harness is `unknown`).
    pub candi_known: bool,
}

/// Minimum Node.js major version (the security lane's audit skill).
pub const NODE_MIN: u64 = crate::security::NODE_MIN as u64;

/// The first `major.minor[.patch]` in `text` (a leading `v` allowed), e.g.
/// `2.1.3` from `claude 2.1.3 (Claude Code)` or `v20.11.0`.
pub fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .filter(|w| !w.is_empty())
        .find_map(|w| {
            let mut it = w.split('.').filter(|p| !p.is_empty());
            let major = it.next()?.parse().ok()?;
            let minor = it.next()?.parse().ok()?;
            let patch = it.next().and_then(|p| p.parse().ok()).unwrap_or(0);
            Some((major, minor, patch))
        })
}

/// candi's `integration status` lines (`label: state (path)`) → state and
/// path by harness name. candi labels antigravity `antigravity-cli` and
/// marks experimental ones `letta (experimental)`; `needs repair` counts as
/// outdated.
pub fn parse_candi_status(out: &str) -> BTreeMap<String, (Candi, Option<PathBuf>)> {
    out.lines()
        .filter_map(|l| {
            let (label, rest) = l.split_once(':')?;
            let label = label.trim();
            let label = label.strip_suffix("(experimental)").unwrap_or(label).trim();
            let label = if label == "antigravity-cli" {
                "antigravity"
            } else {
                label
            };
            let rest = rest.trim_start();
            let state = if rest.starts_with("not installed") {
                Candi::Missing
            } else if rest.starts_with("current") {
                Candi::Installed
            } else if rest.starts_with("outdated") || rest.starts_with("needs repair") {
                Candi::Outdated
            } else {
                return None;
            };
            let path = rest
                .rsplit_once(" (")
                .and_then(|(_, p)| p.trim_end().strip_suffix(')'))
                .filter(|p| !p.is_empty())
                .map(PathBuf::from);
            Some((label.to_string(), (state, path)))
        })
        .collect()
}

fn tool(
    name: &'static str,
    need: Need,
    why: &'static str,
    path: Option<PathBuf>,
    version: Option<String>,
    problem: Option<String>,
) -> Tool {
    Tool {
        name,
        need,
        why,
        ok: problem.is_none(),
        hint: problem.as_ref().and_then(|_| hint(name)),
        path,
        version,
        problem,
    }
}

fn found(name: &'static str, need: Need, why: &'static str, p: &dyn Probe, cmds: &[&str]) -> Tool {
    let path = cmds.iter().find_map(|c| p.lookup(c));
    // ssh has no --version.
    let flag = if name == "ssh" { "-V" } else { "--version" };
    let version = path.as_deref().and_then(|e| p.version(e, flag));
    let problem = path
        .is_none()
        .then(|| format!("not found (looked for {})", cmds.join(", ")));
    tool(name, need, why, path, version, problem)
}

fn tools(p: &dyn Probe) -> Vec<Tool> {
    let mut out = vec![found(
        "git",
        Need::Required,
        "tasks are committed with git",
        p,
        &["git"],
    )];
    // A shell: $SHELL when it exists, else a POSIX one on PATH.
    let shell = p
        .var("SHELL")
        .map(PathBuf::from)
        .filter(|s| p.is_file(s))
        .or_else(|| ["sh", "bash", "zsh"].iter().find_map(|c| p.lookup(c)));
    let problem = shell
        .is_none()
        .then(|| "no $SHELL and no sh, bash or zsh on PATH".to_string());
    out.push(tool(
        "shell",
        Need::Required,
        "agent panes and gates run in it",
        shell,
        None,
        problem,
    ));
    out.push(found(
        "ssh",
        Need::Recommended,
        "remote teams (`up --remote`)",
        p,
        &["ssh"],
    ));
    let mut node = found(
        "node",
        Need::Recommended,
        "the security review lane",
        p,
        &["node"],
    );
    if let Some(v) = &node.version {
        match parse_version(v) {
            Some((m, _, _)) if m >= NODE_MIN => {}
            _ => {
                node.ok = false;
                node.problem = Some(format!("{v}: needs node {NODE_MIN}+"));
                node.hint = hint("node");
            }
        }
    }
    out.push(node);
    out
}

/// What is on this machine. `global_config` is the personal team file's
/// path ([`crate::team::global_path`] for real).
pub fn report(p: &dyn Probe, global_config: Option<PathBuf>) -> Report {
    let tools = tools(p);
    let candi_out = p.candi_status();
    let candi_known = candi_out.is_some();
    let candi = candi_out
        .as_deref()
        .map(parse_candi_status)
        .unwrap_or_default();
    let specs = jg_hook::harness::ALL;
    let paths: Vec<Option<PathBuf>> = specs
        .iter()
        .map(|s| s.commands.iter().find_map(|c| p.lookup(c)))
        .collect();
    // `--version` in parallel: some CLIs start slowly.
    let versions: Vec<Option<String>> = std::thread::scope(|sc| {
        let hs: Vec<_> = paths
            .iter()
            .map(|path| sc.spawn(move || path.as_deref().and_then(|e| p.version(e, "--version"))))
            .collect();
        hs.into_iter().map(|h| h.join().ok().flatten()).collect()
    });
    let harnesses = specs
        .iter()
        .zip(paths)
        .zip(versions)
        .map(|((s, path), version)| Harness {
            kind: s.name,
            supported: s.available,
            installed: path.is_some(),
            semver: version
                .as_deref()
                .and_then(parse_version)
                .map(|(a, b, c)| format!("{a}.{b}.{c}")),
            path,
            version,
            hint: hint(s.name),
            candi: candi.get(s.name).map_or(Candi::Unknown, |c| c.0),
            candi_path: candi.get(s.name).and_then(|c| c.1.clone()),
        })
        .collect();
    let present = global_config.as_deref().is_some_and(|c| p.is_file(c));
    let on_path = p.lookup("jonggrang");
    let current = p.current_exe();
    let canon = |x: &Path| x.canonicalize().unwrap_or_else(|_| x.to_path_buf());
    let same = match (&on_path, &current) {
        (Some(a), Some(b)) => canon(a) == canon(b),
        _ => false,
    };
    Report {
        ok: tools.iter().all(|t| t.ok || t.need != Need::Required),
        tools,
        harnesses,
        global_config: Config {
            path: global_config,
            present,
        },
        binary: Binary {
            on_path,
            current,
            same,
        },
        candi_known,
    }
}

/// The report as pretty JSON.
pub fn render_json(r: &Report) -> String {
    serde_json::to_string_pretty(r).expect("report serialises")
}

fn shown(p: &Option<PathBuf>) -> String {
    p.as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "—".into())
}

/// The report as plain text (colour only when [`crate::style`] allows it).
pub fn render_plain(r: &Report) -> String {
    use std::fmt::Write;
    let mut s = String::new();
    let mark = |ok: bool, need: Need| match (ok, need) {
        (true, _) => green("✔"),
        (false, Need::Required) => red("✗"),
        (false, Need::Recommended) => yellow("!"),
    };
    let _ = writeln!(s, "{}", bold("Tools"));
    for t in &r.tools {
        let need = match t.need {
            Need::Required => "required",
            Need::Recommended => "recommended",
        };
        let detail = match &t.problem {
            Some(p) => p.clone(),
            None => match &t.version {
                Some(v) => format!("{v}  {}", shown(&t.path)),
                None => shown(&t.path),
            },
        };
        let _ = writeln!(
            s,
            " {} {}  {}  {}  {}",
            mark(t.ok, t.need),
            pad(t.name, 6),
            pad(&dim(need), 12),
            detail,
            dim(t.why)
        );
        if let Some(h) = t.hint.filter(|_| !t.ok) {
            let _ = writeln!(s, "     {} {}", dim("install:"), cyan(h));
        }
    }
    let _ = writeln!(s, "\n{}", bold("Harnesses"));
    let w = r.harnesses.iter().map(|h| h.kind.len()).max().unwrap_or(4);
    for h in r.harnesses.iter().filter(|h| h.supported || h.installed) {
        let state = match (h.supported, h.installed) {
            (true, true) => green("ready"),
            (true, false) => yellow("not installed"),
            (false, _) => dim("installed, not supported yet"),
        };
        let candi = match h.candi {
            Candi::Installed => "candi: installed",
            Candi::Outdated => "candi: outdated",
            Candi::Missing => "candi: missing",
            Candi::Unknown => "candi: —",
        };
        let _ = writeln!(
            s,
            "   {}  {}  {}  {}  {}",
            pad(h.kind, w),
            pad(&state, 14),
            pad(&dim(h.semver.as_deref().unwrap_or("—")), 10),
            pad(&dim(candi), 16),
            dim(&shown(&h.path))
        );
        if let Some(hint) = h.hint.filter(|_| h.supported && !h.installed) {
            let _ = writeln!(s, "     {} {}", dim("install:"), cyan(hint));
        }
    }
    let _ = writeln!(s, "\n{}", bold("jonggrang"));
    let cfg = &r.global_config;
    let _ = writeln!(
        s,
        " {} {}  {}",
        mark(cfg.present, Need::Recommended),
        pad("global config", 14),
        match (&cfg.path, cfg.present) {
            (Some(p), true) => p.display().to_string(),
            (Some(p), false) => format!("none yet ({})", p.display()),
            (None, _) => "no home directory".into(),
        }
    );
    let b = &r.binary;
    let _ = writeln!(
        s,
        " {} {}  {}",
        mark(b.same, Need::Recommended),
        pad("on PATH", 14),
        match (&b.on_path, b.same) {
            (Some(p), true) => p.display().to_string(),
            (Some(p), false) => format!(
                "{} (a different copy from {})",
                p.display(),
                shown(&b.current)
            ),
            (None, _) => format!("not on PATH (running {})", shown(&b.current)),
        }
    );
    s
}

/// `jonggrang onboard --check`: print the report. Exit 1 when a required
/// tool is missing.
pub fn run(json: bool) -> anyhow::Result<i32> {
    let r = report(&System, crate::team::global_path());
    if json {
        println!("{}", render_json(&r));
    } else {
        print!("{}", render_plain(&r));
    }
    Ok(if r.ok { 0 } else { 1 })
}

#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::collections::{BTreeSet, HashMap};

    /// A machine with exactly `cmds` on PATH (at /bin/<cmd>), each answering
    /// `--version` from `versions`.
    #[derive(Default)]
    pub struct Fake {
        pub cmds: BTreeSet<String>,
        pub versions: HashMap<String, String>,
        pub vars: HashMap<String, String>,
        pub files: BTreeSet<PathBuf>,
        pub exe: Option<PathBuf>,
        pub candi: Option<String>,
    }

    impl Fake {
        pub fn with(cmds: &[&str]) -> Fake {
            Fake {
                cmds: cmds.iter().map(|c| c.to_string()).collect(),
                ..Fake::default()
            }
        }
        pub fn ver(mut self, cmd: &str, v: &str) -> Fake {
            self.versions.insert(cmd.into(), v.into());
            self
        }
    }

    impl Probe for Fake {
        fn lookup(&self, cmd: &str) -> Option<PathBuf> {
            self.cmds
                .contains(cmd)
                .then(|| PathBuf::from(format!("/bin/{cmd}")))
        }
        fn version(&self, exe: &Path, flag: &str) -> Option<String> {
            let cmd = exe.file_name()?.to_str()?;
            // ssh only answers -V.
            if (cmd == "ssh") != (flag == "-V") {
                return None;
            }
            self.versions.get(cmd).cloned()
        }
        fn var(&self, name: &str) -> Option<String> {
            self.vars.get(name).cloned()
        }
        fn is_file(&self, p: &Path) -> bool {
            self.files.contains(p)
        }
        fn current_exe(&self) -> Option<PathBuf> {
            self.exe.clone()
        }
        fn candi_status(&self) -> Option<String> {
            self.candi.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Fake;
    use super::*;

    fn t<'a>(r: &'a Report, name: &str) -> &'a Tool {
        r.tools.iter().find(|t| t.name == name).unwrap()
    }
    fn h<'a>(r: &'a Report, kind: &str) -> &'a Harness {
        r.harnesses.iter().find(|h| h.kind == kind).unwrap()
    }

    #[test]
    fn onboard_empty_machine_fails_required_and_hints_everything() {
        let r = report(&Fake::default(), None);
        assert!(!r.ok);
        for name in ["git", "shell", "ssh", "node"] {
            let tool = t(&r, name);
            assert!(!tool.ok && tool.problem.is_some(), "{name}");
            assert!(tool.hint.is_some(), "{name} has an install hint");
        }
        assert_eq!(t(&r, "git").need, Need::Required);
        assert_eq!(t(&r, "node").need, Need::Recommended);
        assert_eq!(r.harnesses.len(), jg_hook::harness::ALL.len());
        assert!(r.harnesses.iter().all(|h| !h.installed && h.path.is_none()));
        assert!(!r.candi_known);
        assert!(r.harnesses.iter().all(|h| h.candi == Candi::Unknown));
        assert!(!r.global_config.present);
        assert_eq!(r.binary.on_path, None);
        assert!(!r.binary.same);
    }

    #[test]
    fn onboard_full_machine_is_ok_with_versions() {
        let f = Fake::with(&["git", "sh", "ssh", "node", "claude", "qoder", "jonggrang"])
            .ver("git", "git version 2.43.0")
            .ver("ssh", "OpenSSH_9.6p1")
            .ver("node", "v20.11.1")
            .ver("claude", "2.1.3 (Claude Code)")
            .ver("qoder", "qodercli v0.1.9");
        let r = report(
            &f,
            Some(PathBuf::from("/home/u/.config/jonggrang/jonggrang.yaml")),
        );
        assert!(r.ok);
        assert!(
            r.tools.iter().all(|t| t.ok && t.hint.is_none()),
            "{:?}",
            r.tools
        );
        assert_eq!(t(&r, "shell").path, Some(PathBuf::from("/bin/sh")));
        assert_eq!(t(&r, "git").version.as_deref(), Some("git version 2.43.0"));
        let c = h(&r, "claude");
        assert!(c.supported && c.installed);
        assert_eq!(c.semver.as_deref(), Some("2.1.3"));
        // qodercli is found under its other command name.
        let q = h(&r, "qodercli");
        assert_eq!(q.path, Some(PathBuf::from("/bin/qoder")));
        assert_eq!(q.semver.as_deref(), Some("0.1.9"));
        assert!(!h(&r, "pi").installed);
        let ready: Vec<_> = r
            .harnesses
            .iter()
            .filter(|h| h.supported && h.installed)
            .map(|h| h.kind)
            .collect();
        assert_eq!(ready, ["claude", "qodercli"]);
        assert_eq!(t(&r, "ssh").version.as_deref(), Some("OpenSSH_9.6p1"));
        // Global config path known but no file.
        assert!(!r.global_config.present);
        assert!(r.global_config.path.is_some());
        assert_eq!(r.binary.on_path, Some(PathBuf::from("/bin/jonggrang")));
    }

    #[test]
    fn onboard_shell_from_env_and_old_node() {
        let mut f = Fake::with(&["git", "node"]).ver("node", "v16.20.0");
        f.vars.insert("SHELL".into(), "/usr/bin/fish".into());
        f.files.insert("/usr/bin/fish".into());
        f.files.insert("/cfg/jonggrang.yaml".into());
        let r = report(&f, Some("/cfg/jonggrang.yaml".into()));
        assert!(r.ok, "old node is only recommended");
        assert_eq!(t(&r, "shell").path, Some(PathBuf::from("/usr/bin/fish")));
        let node = t(&r, "node");
        assert!(!node.ok);
        assert!(node.problem.as_deref().unwrap().contains("needs node 18+"));
        assert!(node.hint.is_some());
        assert!(r.global_config.present);
        // A $SHELL that does not exist falls back to PATH.
        let mut f = Fake::with(&["bash"]);
        f.vars.insert("SHELL".into(), "/gone/zsh".into());
        let r = report(&f, None);
        assert_eq!(t(&r, "shell").path, Some(PathBuf::from("/bin/bash")));
        assert!(!r.ok, "git is missing");
    }

    #[test]
    fn onboard_candi_integration_states() {
        let mut f = Fake::with(&["git", "sh", "claude", "pi"]);
        f.candi = Some(
            "pi: current (v9) (/h/.pi/agent/extensions/candi-agent-state.ts)\n\
             claude: outdated (installed v10, expected v11) (/h/.claude/hooks/x.sh)\n\
             codex: not installed (/h/.codex/x.sh)\n\
             antigravity-cli: not installed (/h/.gemini/x.sh)\n\
             letta (experimental): current (v1) (/h/.letta/x.sh)\n\
             garbage line\n"
                .into(),
        );
        let r = report(&f, None);
        assert!(r.candi_known);
        assert_eq!(h(&r, "pi").candi, Candi::Installed);
        assert_eq!(h(&r, "claude").candi, Candi::Outdated);
        assert_eq!(h(&r, "codex").candi, Candi::Missing);
        assert_eq!(h(&r, "antigravity").candi, Candi::Missing);
        assert_eq!(h(&r, "letta").candi, Candi::Installed);
        assert_eq!(
            h(&r, "pi").candi_path,
            Some(PathBuf::from(
                "/h/.pi/agent/extensions/candi-agent-state.ts"
            ))
        );
        assert_eq!(h(&r, "crush").candi_path, None);
        // No candi integration for crush.
        assert_eq!(h(&r, "crush").candi, Candi::Unknown);
    }

    #[test]
    fn onboard_parse_version_forms() {
        assert_eq!(parse_version("v20.11.1"), Some((20, 11, 1)));
        assert_eq!(parse_version("git version 2.43.0"), Some((2, 43, 0)));
        assert_eq!(parse_version("2.1.3 (Claude Code)"), Some((2, 1, 3)));
        assert_eq!(parse_version("codex-cli 0.46.0"), Some((0, 46, 0)));
        assert_eq!(parse_version("OpenSSH_9.6p1"), Some((9, 6, 0)));
        assert_eq!(parse_version("tool 3.2"), Some((3, 2, 0)));
        assert_eq!(parse_version("build 42, 1.0.0"), Some((1, 0, 0)));
        assert_eq!(parse_version("no digits"), None);
        assert_eq!(parse_version(""), None);
    }

    #[test]
    fn onboard_every_supported_harness_has_an_install_hint() {
        for k in jg_hook::harness::KINDS {
            assert!(hint(k).is_some(), "{k} has no install hint");
        }
        for want in [
            "claude",
            "pi",
            "codex",
            "opencode",
            "gemini",
            "qwen",
            "copilot",
            "kimi",
            "crush",
            "omp",
            "kilo",
            "qodercli",
            "antigravity",
        ] {
            assert!(hint(want).is_some(), "{want}");
        }
        // Every hint names a harness the registry knows.
        for (k, _) in INSTALL_HINTS {
            assert!(
                jg_hook::harness::get(k).is_some(),
                "{k} is not in the registry"
            );
        }
        assert_eq!(hint("claude"), Some("npm i -g @anthropic-ai/claude-code"));
    }

    #[test]
    fn onboard_renderers_show_state_and_hints() {
        let f = Fake::with(&["git", "sh", "claude"]).ver("claude", "2.1.3 (Claude Code)");
        let r = report(&f, None);
        let plain = render_plain(&r);
        assert!(plain.contains("claude"));
        assert!(plain.contains("2.1.3"));
        assert!(
            plain.contains("npm i -g @openai/codex"),
            "hint for a missing harness"
        );
        assert!(
            !plain.contains("npm i -g @anthropic-ai/claude-code"),
            "no hint when installed"
        );
        assert!(plain.contains("not on PATH"));
        let v: serde_json::Value = serde_json::from_str(&render_json(&r)).unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(v["tools"][0]["name"], "git");
        assert_eq!(v["tools"][2]["need"], "recommended");
        assert_eq!(v["harnesses"][0]["kind"], "claude");
        assert_eq!(v["harnesses"][0]["candi"], "unknown");
        assert!(v["global_config"].get("present").is_some());
        assert!(v["binary"].get("same").is_some());
    }
}
