//! `init` and `doctor`.
use crate::style::*;
use crate::task::print_json;
use anyhow::{bail, Context};
use jg_proto::Ledger;
use serde_json::json;
use std::path::{Path, PathBuf};

/// Available harnesses, registry order. A const slice so `team.rs` can `.contains`.
pub const KINDS: &[&str] = jg_hook::harness::KINDS;

/// See [`jg_hook::hook_bin`].
pub fn hook_bin() -> anyhow::Result<PathBuf> {
    Ok(jg_hook::hook_bin()?)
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

/// Remove the harness files an older `jonggrang init` wrote into the project
/// ([`jg_hook::harness::migrate`]: only ours, by header or entry), saying
/// what went on stderr. `init` and `up` run it.
pub fn migrate_project_files(root: &Path, quiet: bool) -> anyhow::Result<Vec<PathBuf>> {
    let removed = jg_hook::harness::migrate(root)?;
    if !quiet && !removed.is_empty() {
        eprintln!(
            "{} harness hooks now come at launch from {}; removed jonggrang's old project files:",
            cyan("▶"),
            jg_hook::harness::config_dir(root).join("harness").display()
        );
        for p in &removed {
            let what = if p.exists() { "our entries taken out" } else { "deleted" };
            eprintln!("  {} {}  {}", dim("•"), rel(root, p), dim(what));
        }
    }
    Ok(removed)
}

/// What `init` does, without printing: (created, files written, hook binary).
/// Harness files are written into the project only for a harness that
/// cannot take them at launch ([`jg_hook::harness::needs_project_files`]);
/// the others get them from jonggrang's config dir when they start.
fn apply_init(root: &Path, kinds: &[String]) -> anyhow::Result<(bool, Vec<PathBuf>, PathBuf)> {
    std::fs::create_dir_all(root).with_context(|| format!("create {}", root.display()))?;
    let fresh = !crate::project::is_initialised(root);
    let p = crate::project::open_unchecked(root)?;
    let mut written = vec![jg_core::db_path(root)];
    let gi = ensure_gitignore(root)?;
    if gi {
        written.push(root.join(".gitignore"));
    }
    // The team file (`up` reads it): a commented example, never overwritten.
    let team = crate::team::path(root);
    if !team.exists() {
        std::fs::write(&team, crate::team::EXAMPLE)
            .with_context(|| format!("write {}", team.display()))?;
        written.push(team);
    }
    let bin = hook_bin()?;
    for k in kinds.iter().filter(|k| jg_hook::harness::needs_project_files(k)) {
        written.extend(jg_hook::install(k, root, &bin)?);
    }
    if fresh {
        let _ = p
            .ledger
            .emit("project.init", None, None, json!({"agents": kinds}));
    }
    Ok((fresh, written, bin))
}

/// `jonggrang up` in a project that was never initialised: run `init`,
/// saying so in one line (on stderr, so `--json` output stays clean).
/// Harness hook/MCP files are written only for kinds that cannot take them
/// at launch ([`jg_hook::harness::needs_project_files`]); the others get
/// them from `up` / `agent add` under `.jonggrang/launch/`.
pub fn auto_init(root: &Path) -> anyhow::Result<()> {
    if crate::project::is_initialised(root) {
        return Ok(());
    }
    let kinds: Vec<String> = KINDS
        .iter()
        .filter(|k| jg_hook::harness::needs_project_files(k))
        .map(|k| k.to_string())
        .collect();
    apply_init(root, &kinds)?;
    let hooks = if kinds.is_empty() {
        "hooks + MCP are passed to agents at launch".to_string()
    } else {
        format!("project hooks + MCP for {}", kinds.join(", "))
    };
    eprintln!(
        "{} not initialised yet: ran `jonggrang init` in {} ({hooks})",
        cyan("▶"),
        root.display(),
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
        bail!(
            "unknown agent kind {bad:?}: use {}",
            jg_hook::harness::and_or_list()
        );
    }
    let (fresh, written, bin) = apply_init(root, &kinds)?;
    let removed = migrate_project_files(root, json)?;
    if json {
        print_json(&json!({
            "root": root,
            "bin": bin,
            "agents": kinds,
            "created": fresh,
            "written": written,
            "removed": removed,
            "integration": kinds.iter().map(|k| json!({
                "kind": k, "where": jg_hook::harness::integration(k, root),
            })).collect::<Vec<_>>(),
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
        } else if w.ends_with(crate::team::TEAM_FILE) {
            "team for `up`: the lead alone, max_agents 6 (a personal default can live in ~/.config/jonggrang/jonggrang.yaml)"
        } else if w.ends_with("jonggrang.ts") {
            "pi extension (hooks + tools)"
        } else {
            ""
        };
        println!("  {} {}  {}", dim("•"), pad(&rel(root, w), 32), dim(note));
    }
    for k in &kinds {
        let at = jg_hook::harness::integration(k, root);
        let note = if jg_hook::harness::needs_project_files(k) {
            "written into the project: this harness takes no launch flags or env"
        } else {
            "nothing written into the project"
        };
        println!("  {} {}  {}", dim("•"), pad(&format!("{k}: {at}"), 32), dim(note));
    }
    println!("  {} {}", dim("bin"), dim(&bin.display().to_string()));
    println!(
        "\n  next: {}  then  {}",
        cyan("jonggrang task import plan.yaml"),
        cyan("jonggrang up")
    );
    Ok(0)
}

use jg_hook::on_path;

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
    // Where each harness's hooks and tools come from: launch flags/env
    // with shared files in jonggrang's config dir, or (left over from an
    // older init, until the next init/up removes them) project files.
    for k in KINDS {
        let at = jg_hook::harness::integration(k, root);
        let leftover = at.starts_with("project files from an older");
        add(&format!("{k} hooks"), !leftover, at);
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
