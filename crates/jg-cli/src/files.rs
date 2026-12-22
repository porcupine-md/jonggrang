//! `files`: relief, the session's file manager (our fork in `vendor/relief`).
//!
//! Inside the jonggrang candi session relief opens in a tab of the team's
//! workspace (`files`, or `files:<name>` / `diffs`); anywhere else it runs in
//! the current terminal.
use crate::style::*;
use anyhow::{bail, Context};
use clap::Args;
use jg_runtime::Candi;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Args, Clone, Default)]
pub struct FilesArgs {
    /// File or directory to open (default: the project root). `file:LINE`
    /// works as in relief.
    pub path: Option<String>,
    /// Open on the uncommitted changes (`relief diffs`).
    #[arg(long)]
    pub diffs: bool,
    /// Run relief in this terminal even inside the jonggrang session.
    #[arg(long)]
    pub here: bool,
}

/// Label of the tab `up` creates and `files` (no path) focuses.
pub const FILES_TAB: &str = "files";
/// Label of the `--diffs` tab.
pub const DIFFS_TAB: &str = "diffs";

const INSTALL_HINT: &str = "relief not found: set $JG_RELIEF, put `relief` next to the jonggrang \
     binary or on PATH (build it with scripts/install.sh in the jonggrang checkout)";

/// relief: `$JG_RELIEF`, else next to this binary, else on PATH.
pub fn locate_relief() -> anyhow::Result<PathBuf> {
    let exe = std::env::current_exe().ok();
    let exe_dir = exe
        .as_ref()
        .and_then(|e| e.canonicalize().ok().or(Some(e.clone())))
        .and_then(|e| e.parent().map(Path::to_path_buf));
    let path = std::env::var_os("PATH");
    locate_in(
        std::env::var("JG_RELIEF").ok().as_deref(),
        exe_dir.as_deref(),
        path.as_deref(),
    )
}

fn is_exe(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn locate_in(
    env: Option<&str>,
    exe_dir: Option<&Path>,
    path: Option<&std::ffi::OsStr>,
) -> anyhow::Result<PathBuf> {
    if let Some(e) = env.map(str::trim).filter(|e| !e.is_empty()) {
        let p = PathBuf::from(e);
        if is_exe(&p) {
            return Ok(p);
        }
        bail!("$JG_RELIEF={e} is not an executable file");
    }
    if let Some(p) = exe_dir.map(|d| d.join("relief")).filter(|p| is_exe(p)) {
        return Ok(p);
    }
    if let Some(p) = path
        .into_iter()
        .flat_map(std::env::split_paths)
        .map(|d| d.join("relief"))
        .find(|p| is_exe(p))
    {
        return Ok(p);
    }
    bail!("{INSTALL_HINT}")
}

/// relief's arguments: `[diffs] <target>`, the target made absolute against
/// `cwd` (a trailing `:LINE[:COL]` is kept).
pub fn relief_args(root: &Path, cwd: &Path, path: Option<&str>, diffs: bool) -> Vec<String> {
    let mut args = Vec::new();
    if diffs {
        args.push("diffs".to_string());
    }
    let target = match path.map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) if Path::new(p).is_absolute() => p.to_string(),
        Some(p) => cwd.join(p).display().to_string(),
        None => root.display().to_string(),
    };
    args.push(target);
    args
}

/// relief follows the OS light/dark setting by default; inside candi (always dark)
/// that gives a white editor on a light desktop, so pin dark unless the user chose.
fn relief_appearance() -> String {
    std::env::var("RELIEF_OS_APPEARANCE")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "dark".into())
}

/// The shell line a candi pane runs:
/// `exec env RELIEF_ROOT=<root> RELIEF_OS_APPEARANCE=<a> <relief> <args>`.
/// `exec`, so quitting relief closes the pane (and its tab).
pub fn relief_command(relief: &Path, root: &Path, args: &[String]) -> String {
    let mut words = vec![
        "exec".to_string(),
        "env".to_string(),
        sh_quote(&format!("RELIEF_ROOT={}", root.display())),
        sh_quote(&format!("RELIEF_OS_APPEARANCE={}", relief_appearance())),
        sh_quote(&relief.display().to_string()),
    ];
    words.extend(args.iter().map(|a| sh_quote(a)));
    words.join(" ")
}

/// Shell-quote one word (POSIX sh; also fine for fish/zsh).
pub fn sh_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+:@=".contains(c))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

/// Label for a new relief tab.
pub fn tab_label(path: Option<&str>, diffs: bool) -> String {
    if diffs {
        return DIFFS_TAB.into();
    }
    match path.map(str::trim).filter(|p| !p.is_empty()) {
        None => FILES_TAB.into(),
        Some(p) => {
            let p = p.split(':').next().unwrap_or(p).trim_end_matches('/');
            let name = Path::new(p)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.to_string());
            format!("{FILES_TAB}:{name}")
        }
    }
}

/// The team's candi + workspace when this process runs inside the jonggrang
/// session: `up` recorded a workspace in runtime.json, its candi answers and
/// still has that workspace, and we are in one of its panes (CANDI_PANE_ID,
/// with CANDI_SOCKET_PATH absent or the same socket).
pub fn session(root: &Path) -> Option<(Candi, String)> {
    std::env::var("CANDI_PANE_ID")
        .ok()
        .filter(|s| !s.is_empty())?;
    let rt: Value =
        serde_json::from_str(&std::fs::read_to_string(crate::link::runtime_file(root)).ok()?)
            .ok()?;
    let socket = PathBuf::from(rt.get("socket")?.as_str()?);
    let ws = rt.get("workspace")?.as_str()?.to_string();
    if let Ok(env_sock) = std::env::var("CANDI_SOCKET_PATH") {
        if !env_sock.is_empty() && Path::new(&env_sock) != socket {
            return None;
        }
    }
    let h = Candi::with_socket(socket);
    h.call("workspace.get", json!({ "workspace_id": ws }))
        .ok()?;
    Some((h, ws))
}

/// Tabs of `ws`: (tab_id, label).
fn tabs(h: &Candi, ws: &str) -> anyhow::Result<Vec<(String, String)>> {
    let r = h.call("tab.list", json!({ "workspace_id": ws }))?;
    Ok(r.get("tabs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|t| {
            Some((
                t.get("tab_id")?.as_str()?.to_string(),
                t.get("label")?.as_str()?.to_string(),
            ))
        })
        .collect())
}

/// What happened in candi.
#[derive(Debug, PartialEq, Eq)]
pub enum Opened {
    Focused(String),
    Created { tab: String, pane: String },
}

/// Open relief in a tab of `ws`: focus the existing tab with the same label
/// unless a path is given (then always a new tab), else create one running
/// relief. `focus` false leaves the current tab in front (used by `up`).
#[allow(clippy::too_many_arguments)]
pub fn open_tab(
    h: &Candi,
    ws: &str,
    root: &Path,
    relief: &Path,
    path: Option<&str>,
    diffs: bool,
    cwd: &Path,
    focus: bool,
) -> anyhow::Result<Opened> {
    let label = tab_label(path, diffs);
    let has_path = path.is_some_and(|p| !p.trim().is_empty());
    if !has_path {
        if let Some((id, _)) = tabs(h, ws)?.into_iter().find(|(_, l)| *l == label) {
            if focus {
                h.call("tab.focus", json!({ "tab_id": id }))?;
            }
            return Ok(Opened::Focused(id));
        }
    }
    let r = h
        .call(
            "tab.create",
            json!({
                "workspace_id": ws,
                "cwd": root.display().to_string(),
                "label": label,
                "focus": focus,
                "env": { "JG_ROOT": root.display().to_string() },
            }),
        )
        .context("candi tab.create")?;
    let tab = r
        .pointer("/tab/tab_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let pane = r
        .pointer("/root_pane/pane_id")
        .and_then(Value::as_str)
        .context("candi tab.create: no root pane in the response")?
        .to_string();
    let args = relief_args(root, cwd, path, diffs);
    h.run_in_pane(&pane, &relief_command(relief, root, &args))?;
    let _ = h.set_title(&pane, &label);
    Ok(Opened::Created { tab, pane })
}

/// Open relief from the board: a tab in the session, never this terminal.
/// Returns a one-line status for the board's flash line.
pub fn open_from_board(root: &Path, path: Option<&str>, diffs: bool) -> String {
    let relief = match locate_relief() {
        Ok(d) => d,
        Err(e) => return format!("{e:#}"),
    };
    let Some((h, ws)) = session(root) else {
        let what = if diffs {
            "jonggrang files --diffs".to_string()
        } else {
            format!("jonggrang files {}", path.unwrap_or(""))
        };
        return format!(
            "not inside the jonggrang candi session: run `{}`",
            what.trim()
        );
    };
    let cwd = root.to_path_buf();
    match open_tab(&h, &ws, root, &relief, path, diffs, &cwd, true) {
        Ok(_) => format!("relief: tab {}", tab_label(path, diffs)),
        Err(e) => format!("relief: {e:#}"),
    }
}

/// Needs no initialised project: `root` only decides the tree root and the
/// session lookup.
pub fn run(root: &Path, a: FilesArgs, json: bool) -> anyhow::Result<i32> {
    let relief = locate_relief()?;
    let cwd = std::env::current_dir().unwrap_or_else(|_| root.to_path_buf());
    if !a.here {
        if let Some((h, ws)) = session(root) {
            let o = open_tab(
                &h,
                &ws,
                root,
                &relief,
                a.path.as_deref(),
                a.diffs,
                &cwd,
                true,
            )?;
            let label = tab_label(a.path.as_deref(), a.diffs);
            if json {
                let v = match &o {
                    Opened::Focused(t) => json!({"tab": t, "label": label, "created": false}),
                    Opened::Created { tab, pane } => {
                        json!({"tab": tab, "pane": pane, "label": label, "created": true})
                    }
                };
                crate::task::print_json(&v);
            } else {
                match o {
                    Opened::Focused(t) => println!("{} tab {} ({t})", green("✔"), bold(&label)),
                    Opened::Created { pane, .. } => {
                        println!(
                            "{} relief in tab {} (pane {pane})",
                            green("✔"),
                            bold(&label)
                        )
                    }
                }
            }
            return Ok(0);
        }
    }
    // This terminal: become relief.
    use std::os::unix::process::CommandExt;
    let args = relief_args(root, &cwd, a.path.as_deref(), a.diffs);
    let err = std::process::Command::new(&relief)
        .args(&args)
        .env("RELIEF_ROOT", root)
        .env("RELIEF_OS_APPEARANCE", relief_appearance())
        .exec();
    Err(err).with_context(|| format!("exec {}", relief.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakecandi::FakeCandi;

    #[test]
    fn locate_order_and_hint() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let mk = |rel: &str| {
            let p = d.path().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        };
        let env_relief = mk("env/myrelief");
        let next = mk("bin/relief");
        let on_path = mk("path/relief");
        let path = std::env::join_paths([d.path().join("nothing"), d.path().join("path")]).unwrap();
        let bin = d.path().join("bin");
        let empty = d.path().join("empty");
        assert_eq!(
            locate_in(env_relief.to_str(), Some(&bin), Some(&path)).unwrap(),
            env_relief
        );
        assert_eq!(locate_in(None, Some(&bin), Some(&path)).unwrap(), next);
        assert_eq!(
            locate_in(Some(""), Some(&empty), Some(&path)).unwrap(),
            on_path
        );
        let e = locate_in(None, Some(&empty), None).unwrap_err().to_string();
        assert!(
            e.contains("relief not found") && e.contains("install.sh"),
            "{e}"
        );
        assert!(locate_in(Some("/nope/relief"), Some(&bin), None).is_err());
    }

    #[test]
    fn args_labels_and_command() {
        let root = Path::new("/p");
        let cwd = Path::new("/p/src");
        assert_eq!(relief_args(root, cwd, None, false), ["/p"]);
        assert_eq!(relief_args(root, cwd, None, true), ["diffs", "/p"]);
        assert_eq!(
            relief_args(root, cwd, Some("a.rs:4"), false),
            ["/p/src/a.rs:4"]
        );
        assert_eq!(relief_args(root, cwd, Some("/x/y"), false), ["/x/y"]);
        assert_eq!(tab_label(None, false), "files");
        assert_eq!(tab_label(None, true), "diffs");
        assert_eq!(tab_label(Some("src/main.rs:12"), false), "files:main.rs");
        assert_eq!(tab_label(Some("src/"), false), "files:src");
        assert_eq!(
            relief_command(
                Path::new("/b/relief"),
                Path::new("/my p"),
                &["/my p/a".into()]
            ),
            "exec env 'RELIEF_ROOT=/my p' RELIEF_OS_APPEARANCE=dark /b/relief '/my p/a'"
        );
    }

    #[test]
    fn open_tab_focuses_or_creates() {
        let d = tempfile::tempdir().unwrap();
        let fake = FakeCandi::start(d.path(), |m, p| match m {
            "tab.list" => Ok(json!({"type": "tab_list", "tabs": [
                {"tab_id": "w1:1", "label": "agents"},
                {"tab_id": "w1:2", "label": "files"},
            ]})),
            "tab.create" => Ok(json!({"type": "tab_created",
                "tab": {"tab_id": "w1:3", "label": p["label"]},
                "root_pane": {"pane_id": "w1-9"}})),
            _ => Ok(json!({})),
        });
        let h = Candi::with_socket(&fake.socket);
        let root = Path::new("/p");
        let relief = Path::new("/b/relief");
        // No path: the existing `files` tab is focused, nothing created.
        let o = open_tab(&h, "w1", root, relief, None, false, root, true).unwrap();
        assert_eq!(o, Opened::Focused("w1:2".into()));
        // A path: always a new tab, running relief on it.
        let o = open_tab(&h, "w1", root, relief, Some("src/a.rs"), false, root, true).unwrap();
        assert_eq!(
            o,
            Opened::Created {
                tab: "w1:3".into(),
                pane: "w1-9".into()
            }
        );
        // --diffs with no diffs tab yet: created, unfocused when asked.
        open_tab(&h, "w1", root, relief, None, true, root, false).unwrap();
        let reqs = fake.requests.lock().unwrap().clone();
        let methods: Vec<&str> = reqs.iter().map(|r| r["method"].as_str().unwrap()).collect();
        assert_eq!(
            methods,
            [
                "tab.list",
                "tab.focus",
                "tab.create",
                "pane.send_input",
                "pane.report_metadata",
                "tab.list",
                "tab.create",
                "pane.send_input",
                "pane.report_metadata"
            ]
        );
        assert_eq!(reqs[2]["params"]["label"], "files:a.rs");
        assert_eq!(
            reqs[3]["params"]["text"],
            "exec env RELIEF_ROOT=/p RELIEF_OS_APPEARANCE=dark /b/relief /p/src/a.rs"
        );
        assert_eq!(reqs[6]["params"]["label"], "diffs");
        assert_eq!(reqs[6]["params"]["focus"], false);
        assert_eq!(
            reqs[7]["params"]["text"],
            "exec env RELIEF_ROOT=/p RELIEF_OS_APPEARANCE=dark /b/relief diffs /p"
        );
    }
}

/// The file the board's `f` opens for a task: its first touched file that
/// still exists, else the existing literal prefix of its first lease glob
/// (`src/todos/**` → `src/todos`). Relative to `root`.
pub fn task_file(root: &Path, touched: &[String], globs: &[String]) -> Option<String> {
    let exists = |rel: &str| !rel.is_empty() && root.join(rel).exists();
    if let Some(t) = touched.iter().find(|t| exists(t)) {
        return Some(t.clone());
    }
    globs.iter().find_map(|g| {
        let lit: Vec<&str> = g
            .split('/')
            .take_while(|c| !c.contains(['*', '?', '[', '{']))
            .collect();
        let lit = lit.join("/");
        let lit = lit.trim_end_matches('/');
        exists(lit).then(|| lit.to_string())
    })
}

#[cfg(test)]
mod task_file_tests {
    use super::task_file;

    #[test]
    fn touched_first_then_glob_prefix() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("src/todos")).unwrap();
        std::fs::write(d.path().join("src/todos/a.rs"), "").unwrap();
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let globs = s(&["nope/**", "src/todos/**"]);
        assert_eq!(
            task_file(d.path(), &s(&["gone.rs", "src/todos/a.rs"]), &globs).as_deref(),
            Some("src/todos/a.rs")
        );
        assert_eq!(
            task_file(d.path(), &[], &globs).as_deref(),
            Some("src/todos")
        );
        assert_eq!(task_file(d.path(), &[], &s(&["**/*.rs"])), None);
    }
}
