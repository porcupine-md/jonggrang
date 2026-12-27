//! `files` / `git`: the viewer (crate `jg-view`): file tree, code with
//! syntax highlighting, markdown preview, diffs against HEAD, and the
//! lazygit-style Git view (`jonggrang git`).
//!
//! Inside the jonggrang candi session it opens in a tab of the team's
//! workspace (`files`, or `files:<name>` / `diffs` / `git`) running
//! `jonggrang files|git --here …`; anywhere else it runs in the current
//! terminal.
use crate::style::*;
use anyhow::Context;
use clap::Args;
use jg_runtime::Candi;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Args, Clone, Default)]
pub struct FilesArgs {
    /// File or directory to open (default: the project root); `file:LINE`
    /// scrolls to that line.
    pub path: Option<String>,
    /// Open on the uncommitted changes (changed files + diffs vs HEAD).
    #[arg(long)]
    pub diffs: bool,
    /// Open on the Changes view: recent task commits and the uncommitted
    /// diff (the `changes` tab).
    #[arg(long, conflicts_with = "diffs")]
    pub changes: bool,
    /// With the Changes view: select this task's newest commit.
    #[arg(long, value_name = "TASK", conflicts_with = "diffs")]
    pub task: Option<String>,
    /// Open on the Issues view: the repository's open issues (the
    /// `issues` tab; data from `jonggrang issues`).
    #[arg(long, conflicts_with_all = ["diffs", "changes", "task"])]
    pub issues: bool,
    /// Run the viewer in this terminal even inside the jonggrang session.
    #[arg(long)]
    pub here: bool,
}

/// Label of the tab `up` creates and `files` (no path) focuses.
pub const FILES_TAB: &str = "files";
/// Label of the `--diffs` tab.
pub const DIFFS_TAB: &str = "diffs";
/// Label of the `jonggrang git` tab.
pub const GIT_TAB: &str = "git";
/// Label of the Changes view's tab (`files --changes`).
pub const CHANGES_TAB: &str = "changes";
/// Label of the Issues view's tab (`files --issues`).
pub const ISSUES_TAB: &str = "issues";

/// `jonggrang git`: the viewer on its Git view.
#[derive(Args, Clone, Default)]
pub struct GitArgs {
    /// Run in this terminal even inside the jonggrang session.
    #[arg(long)]
    pub here: bool,
}

/// Which view a viewer tab starts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Files,
    Diffs,
    Git,
    /// Recent task commits and the uncommitted diff.
    Changes,
    /// The repository's open issues.
    Issues,
}

impl View {
    fn from_diffs(diffs: bool) -> View {
        if diffs {
            View::Diffs
        } else {
            View::Files
        }
    }
}

/// This binary: the viewer is `jonggrang files --here …`.
pub fn self_exe() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("jonggrang"))
}

/// The target as the viewer gets it: made absolute against `cwd`, a
/// trailing `:LINE[:COL]` kept. `None` means the project root.
pub fn target_arg(cwd: &Path, path: Option<&str>) -> Option<String> {
    match path.map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) if Path::new(p).is_absolute() => Some(p.to_string()),
        Some(p) => Some(cwd.join(p).display().to_string()),
        None => None,
    }
}

/// The shell line a candi pane runs:
/// `exec <jonggrang> --root <root> files --here [--diffs] [<target>]`.
/// `exec`, so quitting the viewer closes the pane (and its tab).
/// The Git view is `exec <jonggrang> --root <root> git --here`.
pub fn view_command(exe: &Path, root: &Path, target: Option<&str>, view: View) -> String {
    let mut words = vec![
        "exec".to_string(),
        sh_quote(&exe.display().to_string()),
        "--root".into(),
        sh_quote(&root.display().to_string()),
        if view == View::Git { "git" } else { "files" }.into(),
        "--here".into(),
    ];
    if view == View::Diffs {
        words.push("--diffs".into());
    }
    if view == View::Changes {
        words.push("--changes".into());
    }
    if view == View::Issues {
        words.push("--issues".into());
    }
    if matches!(view, View::Git | View::Changes | View::Issues) {
        return words.join(" ");
    }
    if let Some(t) = target {
        words.push(sh_quote(t));
    }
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

/// Label for a new viewer tab.
pub fn tab_label(path: Option<&str>, diffs: bool) -> String {
    view_label(path, View::from_diffs(diffs))
}

/// Label for a new tab of `view`.
pub fn view_label(path: Option<&str>, view: View) -> String {
    match view {
        View::Diffs => return DIFFS_TAB.into(),
        View::Git => return GIT_TAB.into(),
        View::Changes => return CHANGES_TAB.into(),
        View::Issues => return ISSUES_TAB.into(),
        View::Files => {}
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

/// Open the viewer in a tab of `ws`: focus the existing tab with the same
/// label unless a path is given (then always a new tab), else create one
/// running `exe files --here`. `focus` false leaves the current tab in front
/// (used by `up`).
#[allow(clippy::too_many_arguments)]
pub fn open_tab(
    h: &Candi,
    ws: &str,
    root: &Path,
    exe: &Path,
    path: Option<&str>,
    diffs: bool,
    cwd: &Path,
    focus: bool,
) -> anyhow::Result<Opened> {
    open_view_tab(h, ws, root, exe, path, View::from_diffs(diffs), cwd, focus)
}

/// [`open_tab`] for any view (`git` → the `git` tab).
#[allow(clippy::too_many_arguments)]
pub fn open_view_tab(
    h: &Candi,
    ws: &str,
    root: &Path,
    exe: &Path,
    path: Option<&str>,
    view: View,
    cwd: &Path,
    focus: bool,
) -> anyhow::Result<Opened> {
    let path = if matches!(view, View::Git | View::Changes | View::Issues) {
        None
    } else {
        path
    };
    let label = view_label(path, view);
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
    let target = target_arg(cwd, path);
    let command = view_command(exe, root, target.as_deref(), view);
    h.run_in_pane(&pane, &command)?;
    let _ = h.set_title(&pane, &label);
    // `agent restart --pane` (candi's Restart pane) runs it again.
    crate::agentcmd::record_pane_launch(root, &pane, &command, &label);
    Ok(Opened::Created { tab, pane })
}

/// Open the viewer from the board: a tab in the session, never this
/// terminal. Returns a one-line status for the board's flash line.
pub fn open_from_board(root: &Path, path: Option<&str>, diffs: bool) -> String {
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
    match open_tab(&h, &ws, root, &self_exe(), path, diffs, &cwd, true) {
        Ok(_) => format!("files: tab {}", tab_label(path, diffs)),
        Err(e) => format!("files: {e:#}"),
    }
}

/// Needs no initialised project: `root` only decides the tree root and the
/// session lookup.
pub fn run(root: &Path, a: FilesArgs, json: bool) -> anyhow::Result<i32> {
    let view = if a.issues {
        View::Issues
    } else if a.changes || a.task.is_some() {
        View::Changes
    } else {
        View::from_diffs(a.diffs)
    };
    open_viewer(root, a.path, view, a.task, a.here, json)
}

/// `jonggrang git`: the viewer on its Git view (a `git` tab in the session).
pub fn run_git(root: &Path, a: GitArgs, json: bool) -> anyhow::Result<i32> {
    open_viewer(root, None, View::Git, None, a.here, json)
}

/// jonggrang task id → the agent it is (or was) assigned to, for labelling
/// agent commits in the Git view. Empty without an initialised project.
pub fn task_agents(root: &Path) -> std::collections::HashMap<String, String> {
    use jg_proto::Ledger;
    if !crate::project::is_initialised(root) {
        return Default::default();
    }
    let Ok(p) = crate::project::open_unchecked(root) else {
        return Default::default();
    };
    p.ledger
        .list_tasks(None)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|t| Some((t.id, t.assignee?)))
        .collect()
}

/// The file the board writes a task id into; the Changes view reads it,
/// selects that task's commit and removes the file.
pub fn changes_select_file(root: &Path) -> PathBuf {
    root.join(".jonggrang").join("changes-select")
}

/// The board's `d`: show `task` in the `changes` tab (created if needed).
/// `None` outside the candi session (the board then shows the diff
/// itself); else a line for the board's flash.
pub fn show_task_changes(root: &Path, task: &str) -> Option<String> {
    let (h, ws) = session(root)?;
    let f = changes_select_file(root);
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Err(e) = std::fs::write(&f, format!("{task}\n")) {
        return Some(format!("changes: {e}"));
    }
    match open_view_tab(&h, &ws, root, &self_exe(), None, View::Changes, root, true) {
        Ok(_) => Some(format!("changes: {task}")),
        Err(e) => {
            let _ = std::fs::remove_file(&f);
            Some(format!("changes: {e:#}"))
        }
    }
}

fn open_viewer(
    root: &Path,
    path: Option<String>,
    view: View,
    task: Option<String>,
    here: bool,
    json: bool,
) -> anyhow::Result<i32> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| root.to_path_buf());
    if !here {
        if let Some((h, ws)) = session(root) {
            if let Some(t) = &task {
                std::fs::create_dir_all(root.join(".jonggrang"))?;
                std::fs::write(changes_select_file(root), format!("{t}\n"))
                    .context("ask the changes tab to show the task")?;
            }
            let o = open_view_tab(
                &h,
                &ws,
                root,
                &self_exe(),
                path.as_deref(),
                view,
                &cwd,
                true,
            )?;
            let label = view_label(path.as_deref(), view);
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
                            "{} viewer in tab {} (pane {pane})",
                            green("✔"),
                            bold(&label)
                        )
                    }
                }
            }
            return Ok(0);
        }
    }
    // This terminal: run the viewer here.
    jg_view::run(jg_view::Opts {
        root: root.to_path_buf(),
        target: path,
        diffs: view == View::Diffs,
        git: view == View::Git,
        changes: view == View::Changes,
        task,
        select_file: (view == View::Changes).then(|| changes_select_file(root)),
        issues: view == View::Issues,
        jonggrang: Some(self_exe()),
        cwd,
        agents: task_agents(root),
        review: crate::project::is_initialised(root).then(|| crate::link::review_sink(root)),
    })?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakecandi::FakeCandi;

    #[test]
    fn targets_labels_and_command() {
        let cwd = Path::new("/p/src");
        assert_eq!(target_arg(cwd, None), None);
        assert_eq!(target_arg(cwd, Some(" ")), None);
        assert_eq!(
            target_arg(cwd, Some("a.rs:4")).as_deref(),
            Some("/p/src/a.rs:4")
        );
        assert_eq!(target_arg(cwd, Some("/x/y")).as_deref(), Some("/x/y"));
        assert_eq!(tab_label(None, false), "files");
        assert_eq!(tab_label(None, true), "diffs");
        assert_eq!(tab_label(Some("src/main.rs:12"), false), "files:main.rs");
        assert_eq!(tab_label(Some("src/"), false), "files:src");
        assert_eq!(
            view_command(
                Path::new("/b/jonggrang"),
                Path::new("/my p"),
                Some("/my p/a"),
                View::Files
            ),
            "exec /b/jonggrang --root '/my p' files --here '/my p/a'"
        );
        assert_eq!(
            view_command(
                Path::new("/b/jonggrang"),
                Path::new("/p"),
                None,
                View::Diffs
            ),
            "exec /b/jonggrang --root /p files --here --diffs"
        );
        assert_eq!(
            view_command(Path::new("/b/jonggrang"), Path::new("/p"), None, View::Git),
            "exec /b/jonggrang --root /p git --here"
        );
        assert_eq!(view_label(Some("x.rs"), View::Git), "git");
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
        let exe = Path::new("/b/jonggrang");
        // No path: the existing `files` tab is focused, nothing created.
        let o = open_tab(&h, "w1", root, exe, None, false, root, true).unwrap();
        assert_eq!(o, Opened::Focused("w1:2".into()));
        // A path: always a new tab, running the viewer on it.
        let o = open_tab(&h, "w1", root, exe, Some("src/a.rs"), false, root, true).unwrap();
        assert_eq!(
            o,
            Opened::Created {
                tab: "w1:3".into(),
                pane: "w1-9".into()
            }
        );
        // --diffs with no diffs tab yet: created, unfocused when asked.
        open_tab(&h, "w1", root, exe, None, true, root, false).unwrap();
        // git: a `git` tab running `git --here`.
        open_view_tab(&h, "w1", root, exe, None, View::Git, root, true).unwrap();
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
            "exec /b/jonggrang --root /p files --here /p/src/a.rs"
        );
        assert_eq!(reqs[6]["params"]["label"], "diffs");
        assert_eq!(reqs[6]["params"]["focus"], false);
        assert_eq!(
            reqs[7]["params"]["text"],
            "exec /b/jonggrang --root /p files --here --diffs"
        );
        assert_eq!(reqs[10]["params"]["label"], "git");
        assert_eq!(
            reqs[11]["params"]["text"],
            "exec /b/jonggrang --root /p git --here"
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
