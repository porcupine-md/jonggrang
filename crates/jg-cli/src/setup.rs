//! `init` and `doctor`.
use crate::style::*;
use crate::task::print_json;
use anyhow::{bail, Context};
use jg_proto::Ledger;
use serde_json::json;
use std::path::{Path, PathBuf};

pub const KINDS: &[&str] = &["claude", "pi"];

/// This binary, canonicalized: what hooks and MCP configs point at.
pub fn self_bin() -> anyhow::Result<PathBuf> {
    let exe = std::env::current_exe().context("locate jonggrang binary")?;
    Ok(exe.canonicalize().unwrap_or(exe))
}

/// What hooks, `.mcp.json` and the Pi extension call: the bare command
/// `jonggrang` when it resolves on PATH to this very binary (so configs
/// survive a reinstall and read cleanly), else this binary's absolute path.
pub fn hook_bin() -> anyhow::Result<PathBuf> {
    let me = self_bin()?;
    Ok(bare_if_on_path(&me, on_path("jonggrang").as_deref()))
}

fn bare_if_on_path(me: &Path, on_path: Option<&Path>) -> PathBuf {
    let same = on_path
        .and_then(|p| p.canonicalize().ok())
        .is_some_and(|p| p == me);
    if same {
        PathBuf::from("jonggrang")
    } else {
        me.to_path_buf()
    }
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .map(|r| r.display().to_string())
        .unwrap_or_else(|_| p.display().to_string())
}

/// Lines `init` makes sure are git-ignored: jonggrang's own state except the
/// project memory (`.jonggrang/memory/` is committed with the code, so each
/// branch carries its own), and the bytecode Python gates leave behind
/// (otherwise every gate run leaves untracked `__pycache__/` folders).
const IGNORED: &[(&str, &[&str])] = &[
    ("/.jonggrang/*", &["/.jonggrang/*", ".jonggrang/*"]),
    (
        "!/.jonggrang/memory/",
        &[
            "!/.jonggrang/memory/",
            "!/.jonggrang/memory",
            "!.jonggrang/memory/",
        ],
    ),
    (
        "__pycache__/",
        &["__pycache__", "__pycache__/", "**/__pycache__/"],
    ),
    ("*.pyc", &["*.pyc", "*.py[cod]", "*.py[co]"]),
];

/// Append the [`IGNORED`] lines missing from `<root>/.gitignore`.
/// Returns true when the file changed.
fn ensure_gitignore(root: &Path) -> anyhow::Result<bool> {
    let p = root.join(".gitignore");
    let cur = match std::fs::read_to_string(&p) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("read {}", p.display())),
    };
    // Migrate the old whole-directory rule (it would hide the memory): the
    // first such line becomes the two new ones, later copies are dropped.
    const LEGACY: &[&str] = &[".jonggrang", ".jonggrang/", "/.jonggrang", "/.jonggrang/"];
    let mut migrated = false;
    let mut kept: Vec<String> = Vec::new();
    for l in cur.lines() {
        if LEGACY.contains(&l.trim()) {
            if !migrated {
                for (line, alts) in &IGNORED[..2] {
                    if !cur.lines().any(|l| alts.contains(&l.trim())) {
                        kept.push(line.to_string());
                    }
                }
            }
            migrated = true;
        } else {
            kept.push(l.to_string());
        }
    }
    let cur = if migrated {
        let mut s = kept.join("\n");
        s.push('\n');
        s
    } else {
        cur
    };
    let missing: Vec<&str> = IGNORED
        .iter()
        .filter(|(_, alts)| !cur.lines().any(|l| alts.contains(&l.trim())))
        .map(|(line, _)| *line)
        .collect();
    if missing.is_empty() && !migrated {
        return Ok(false);
    }
    let mut next = cur;
    if !next.is_empty() && !next.ends_with('\n') {
        next.push('\n');
    }
    for line in missing {
        next.push_str(line);
        next.push('\n');
    }
    std::fs::write(&p, next).with_context(|| format!("write {}", p.display()))?;
    Ok(true)
}

/// What `init` does, without printing: (created, files written, hook binary).
fn apply_init(root: &Path, kinds: &[String]) -> anyhow::Result<(bool, Vec<PathBuf>, PathBuf)> {
    std::fs::create_dir_all(root).with_context(|| format!("create {}", root.display()))?;
    let fresh = !crate::project::is_initialised(root);
    let p = crate::project::open_unchecked(root)?;
    let mut written = vec![jg_core::db_path(root)];
    let gi = ensure_gitignore(root)?;
    if gi {
        written.push(root.join(".gitignore"));
    }
    let bin = hook_bin()?;
    for k in kinds {
        written.extend(jg_hook::install(k, root, &bin)?);
    }
    if fresh {
        let _ = p
            .ledger
            .emit("project.init", None, None, json!({"agents": kinds}));
    }
    Ok((fresh, written, bin))
}

/// `jonggrang up` in a project that was never initialised: run `init` for
/// every agent kind, saying so in one line (on stderr, so `--json` output
/// stays clean).
pub fn auto_init(root: &Path) -> anyhow::Result<()> {
    if crate::project::is_initialised(root) {
        return Ok(());
    }
    let kinds: Vec<String> = KINDS.iter().map(|k| k.to_string()).collect();
    apply_init(root, &kinds)?;
    eprintln!(
        "{} not initialised yet: ran `jonggrang init` in {} (hooks + MCP for {})",
        cyan("▶"),
        root.display(),
        kinds.join(", ")
    );
    Ok(())
}

pub fn init(root: &Path, agents: &[String], json: bool) -> anyhow::Result<i32> {
    let kinds: Vec<String> = agents
        .iter()
        .map(|k| k.trim().to_lowercase())
        .filter(|k| !k.is_empty())
        .collect();
    if let Some(bad) = kinds.iter().find(|k| !KINDS.contains(&k.as_str())) {
        bail!("unknown agent kind {bad:?}: use claude and/or pi");
    }
    let (fresh, written, bin) = apply_init(root, &kinds)?;
    if json {
        print_json(&json!({
            "root": root,
            "bin": bin,
            "agents": kinds,
            "created": fresh,
            "written": written,
        }));
        return Ok(0);
    }
    println!(
        "{} {} jonggrang in {}",
        green("✔"),
        if fresh { "initialised" } else { "refreshed" },
        bold(&root.display().to_string())
    );
    for w in &written {
        let note = if w.ends_with("state.db") {
            "board, leases, link bus"
        } else if w.ends_with(".gitignore") {
            "ignores .jonggrang/ and Python bytecode"
        } else if w.ends_with("settings.json") {
            "claude hooks"
        } else if w.ends_with(".mcp.json") {
            "claude MCP server"
        } else if w.ends_with("jonggrang.ts") {
            "pi extension (hooks + tools)"
        } else {
            ""
        };
        println!("  {} {}  {}", dim("•"), pad(&rel(root, w), 32), dim(note));
    }
    println!("  {} {}", dim("bin"), dim(&bin.display().to_string()));
    println!(
        "\n  next: {}  then  {}",
        cyan("jonggrang task import plan.yaml"),
        cyan("jonggrang up")
    );
    Ok(0)
}

fn on_path(cmd: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(cmd))
        .find(|p| p.is_file())
}

pub fn doctor(root: &Path, json: bool) -> anyhow::Result<i32> {
    let mut checks: Vec<(String, bool, String)> = Vec::new();
    let mut add = |name: &str, ok: bool, detail: String| checks.push((name.into(), ok, detail));

    match jg_runtime::Candi::connect() {
        Ok(h) => match h.ping() {
            Ok(()) => add(
                "candi",
                true,
                format!("socket {}", h.socket_path().display()),
            ),
            Err(e) => add("candi", false, e.to_string()),
        },
        Err(e) => add("candi", false, e.to_string()),
    }
    for k in KINDS {
        match on_path(k) {
            Some(p) => add(&format!("{k} on PATH"), true, p.display().to_string()),
            None => add(&format!("{k} on PATH"), false, "not found".into()),
        }
    }
    let db = jg_core::db_path(root);
    if db.is_file() {
        match crate::project::open(root) {
            Ok(p) => match p.ledger.list_tasks(None) {
                Ok(t) => add(
                    "database",
                    true,
                    format!("{} ({} tasks)", rel(root, &db), t.len()),
                ),
                Err(e) => add("database", false, e.to_string()),
            },
            Err(e) => add("database", false, format!("{e:#}")),
        }
    } else {
        add("database", false, "missing: run `jonggrang init`".into());
    }
    let bin = hook_bin().ok();
    let settings = root.join(".claude/settings.json");
    let claude_ok = std::fs::read_to_string(&settings)
        .map(|s| s.contains(" hook pre_tool --agent claude"))
        .unwrap_or(false);
    add(
        "claude hooks",
        claude_ok,
        if claude_ok {
            rel(root, &settings)
        } else {
            "not installed: jonggrang init --agents claude".into()
        },
    );
    let mcp_ok = std::fs::read_to_string(root.join(".mcp.json"))
        .map(|s| s.contains("jonggrang"))
        .unwrap_or(false);
    add(
        "claude MCP",
        mcp_ok,
        if mcp_ok {
            ".mcp.json".into()
        } else {
            "not installed".into()
        },
    );
    let ext = root.join(".pi/extensions/jonggrang.ts");
    let pi_ok = ext.is_file();
    add(
        "pi extension",
        pi_ok,
        if pi_ok {
            rel(root, &ext)
        } else {
            "not installed: jonggrang init --agents pi".into()
        },
    );
    if let Some(b) = &bin {
        let s = std::fs::read_to_string(&settings).unwrap_or_default()
            + &std::fs::read_to_string(&ext).unwrap_or_default();
        let b = b.display().to_string();
        if (claude_ok || pi_ok) && !s.contains(&b) {
            add(
                "hook binary",
                false,
                format!("hooks point at another jonggrang binary; re-run init to use {b}"),
            );
        }
    }
    let gi = std::fs::read_to_string(root.join(".gitignore"))
        .map(|s| {
            s.lines()
                .any(|l| l.trim().trim_matches('/') == ".jonggrang")
        })
        .unwrap_or(false);
    add(
        ".gitignore",
        gi,
        if gi {
            ".jonggrang/ ignored".into()
        } else {
            ".jonggrang/ not ignored".into()
        },
    );

    let all_ok = checks.iter().all(|c| c.1);
    if json {
        let v: Vec<_> = checks
            .iter()
            .map(|(n, ok, d)| json!({"check": n, "ok": ok, "detail": d}))
            .collect();
        print_json(&json!({"ok": all_ok, "checks": v}));
    } else {
        for (n, ok, d) in &checks {
            let mark = if *ok { green("✔") } else { red("✗") };
            println!(" {mark} {}  {}", pad(n, 14), dim(d));
        }
    }
    Ok(if all_ok { 0 } else { 1 })
}

#[cfg(test)]
mod hook_bin_tests {
    use super::*;

    #[test]
    fn bare_only_when_path_resolves_to_self() {
        let dir = tempfile::tempdir().unwrap();
        let me = dir.path().join("real/jonggrang");
        std::fs::create_dir_all(me.parent().unwrap()).unwrap();
        std::fs::write(&me, "").unwrap();
        let me = me.canonicalize().unwrap();
        let link = dir.path().join("jonggrang");
        std::os::unix::fs::symlink(&me, &link).unwrap();
        let other = dir.path().join("other");
        std::fs::write(&other, "").unwrap();
        assert_eq!(
            bare_if_on_path(&me, Some(&link)),
            PathBuf::from("jonggrang")
        );
        assert_eq!(bare_if_on_path(&me, Some(&other)), me);
        assert_eq!(bare_if_on_path(&me, None), me);
    }
}
