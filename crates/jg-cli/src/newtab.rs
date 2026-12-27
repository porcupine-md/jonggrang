//! `jonggrang tab kinds|new`: what candi's "New tab" chooser offers inside a
//! jonggrang project, and opening one of those tabs (files, git, board,
//! changes, issues) the way `up` opens them, with the launch recorded so
//! candi's "Restart pane" works on it.
use crate::files::View;
use crate::project::Project;
use crate::style::*;
use crate::task::print_json;
use crate::team::{TabKind, Team};
use anyhow::{bail, Context};
use clap::Subcommand;
use jg_proto::Ledger;
use serde_json::{json, Value};
use std::path::Path;

#[derive(Subcommand, Debug)]
pub enum TabCmd {
    /// What a new tab can run in this project: shell, files, git, board,
    /// and changes / issues when the team file has those tabs.
    Kinds,
    /// Open a new tab running KIND (files | git | board | changes |
    /// issues) in the team's candi space, as `up` starts that pane. A board
    /// that already runs is shown and focused instead (never a second
    /// orchestrator).
    New {
        kind: String,
        /// Candi workspace to open it in (default: the team's space).
        #[arg(long)]
        workspace: Option<String>,
    },
}

pub fn run(p: &Project, c: TabCmd, json: bool) -> anyhow::Result<i32> {
    match c {
        TabCmd::Kinds => {
            let team = Team::load_or_default(&p.root)?;
            let k = kinds(&team);
            if json {
                print_json(&json!({ "kinds": k }));
            } else {
                println!("{}", k.join(" "));
            }
            Ok(0)
        }
        TabCmd::New { kind, workspace } => new_tab(p, &kind, workspace.as_deref(), json),
    }
}

/// The kinds offered, in chooser order: shell, files, git, board, then
/// changes and issues when a `kind: changes` / `kind: issues` tab exists.
pub fn kinds(team: &Team) -> Vec<&'static str> {
    let mut v = vec!["shell", "files", "git", "board"];
    let has = |k: TabKind| team.tabs.iter().any(|t| t.kind == k);
    if has(TabKind::Changes) {
        v.push("changes");
    }
    if has(TabKind::Issues) {
        v.push("issues");
    }
    v
}

/// The tab label and the shell line typed into its pane for `kind`: the
/// same commands `up` uses (`exec … files --here`, `exec … board`, …).
pub fn launch(kind: &str, exe: &Path, root: &Path) -> anyhow::Result<(String, String)> {
    let view = match kind {
        "board" => {
            let exe = crate::orchestrate::sh_quote(&exe.display().to_string());
            return Ok(("board".into(), format!("exec {exe} board")));
        }
        "files" => View::Files,
        "git" => View::Git,
        "changes" => View::Changes,
        "issues" => View::Issues,
        k => bail!("unknown tab kind {k:?}: use files, git, board, changes or issues"),
    };
    Ok((
        crate::files::view_label(None, view),
        crate::files::view_command(exe, root, None, view),
    ))
}

fn runtime(root: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(crate::link::runtime_file(root)).ok()?).ok()
}

/// What `tab new board` does with the board pane recorded in runtime.json.
#[derive(Debug, PartialEq, Eq)]
enum BoardOpen {
    /// The recorded board pane is alive: show and focus it.
    Reuse(String),
    /// No live board: open one and record it as `board_pane`.
    Open,
}

fn board_open(recorded: Option<String>, alive: impl Fn(&str) -> bool) -> BoardOpen {
    match recorded {
        Some(b) if alive(&b) => BoardOpen::Reuse(b),
        _ => BoardOpen::Open,
    }
}

/// Record `pane` as runtime.json's `board_pane`, keeping every other key, so
/// the next `tab new board` (and board hide/show, compact, relayout,
/// Restart pane) finds it.
fn record_board_pane(root: &Path, pane: &str) -> anyhow::Result<()> {
    let mut rt = runtime(root)
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    rt["board_pane"] = json!(pane);
    std::fs::write(
        crate::link::runtime_file(root),
        serde_json::to_string_pretty(&rt)?,
    )?;
    Ok(())
}

fn new_tab(p: &Project, kind: &str, workspace: Option<&str>, json: bool) -> anyhow::Result<i32> {
    let exe = crate::files::self_exe();
    let (label, command) = launch(kind, &exe, &p.root)?;
    let r = crate::agentcmd::running(p)?;
    if kind == "board" {
        if let BoardOpen::Reuse(pane) = board_open(crate::link::board_pane(&p.root), |b| {
            r.h.pane_exists(b).unwrap_or(false)
        }) {
            // One board per team: every board runs the orchestrator.
            if crate::placement::board::hidden(p).is_some() {
                crate::placement::board::show(p, json)?;
            }
            let _ = r.h.call("pane.focus", json!({ "pane_id": pane }));
            if json {
                print_json(&json!({"kind": kind, "pane_id": pane, "reused": true}));
            } else {
                println!("{} the board already runs: focused pane {pane}", green("✔"));
            }
            return Ok(0);
        }
    }
    let ws = workspace
        .filter(|w| {
            r.h.call("workspace.get", json!({ "workspace_id": w }))
                .is_ok()
        })
        .map(str::to_string)
        .unwrap_or_else(|| r.ws.clone());
    let rt = runtime(&p.root).unwrap_or_default();
    let socket = rt["socket"].as_str().unwrap_or_default();
    let spec = crate::orchestrate::board_spec(p, rt["session"].as_str(), Path::new(socket));
    let mut env = spec.env;
    if socket.is_empty() {
        env.remove("CANDI_SOCKET_PATH");
    }
    let res =
        r.h.call(
            "tab.create",
            json!({
                "workspace_id": ws,
                "cwd": p.root.display().to_string(),
                "label": label,
                "focus": true,
                "env": env,
            }),
        )
        .context("candi tab.create")?;
    let tab = res
        .pointer("/tab/tab_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let pane = res
        .pointer("/root_pane/pane_id")
        .and_then(Value::as_str)
        .context("candi tab.create: no root pane in the response")?
        .to_string();
    if kind == "board" {
        // Before the board starts, so a second `tab new board` reuses it.
        record_board_pane(&p.root, &pane).context("record board_pane in runtime.json")?;
    }
    r.h.run_in_pane(&pane, &command)?;
    let _ = r.h.set_title(&pane, &label);
    crate::agentcmd::record_pane_launch(&p.root, &pane, &command, &label);
    let _ = p.ledger.emit(
        "tab.opened",
        None,
        None,
        json!({"kind": kind, "tab": tab, "pane": pane}),
    );
    if json {
        print_json(&json!({"kind": kind, "tab_id": tab, "pane_id": pane, "reused": false}));
    } else {
        println!("{} {kind} in a new tab {tab}, pane {pane}", green("✔"));
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_add_changes_and_issues_only_when_the_team_has_them() {
        let mut team: Team = serde_yaml::from_str("tabs:\n  - name: team\n").unwrap();
        assert_eq!(kinds(&team), ["shell", "files", "git", "board"]);
        team = serde_yaml::from_str(
            "tabs:\n  - name: team\n  - name: issues\n    kind: issues\n  - name: changes\n    kind: changes\n",
        )
        .unwrap();
        assert_eq!(
            kinds(&team),
            ["shell", "files", "git", "board", "changes", "issues"]
        );
    }

    #[test]
    fn a_second_board_tab_reuses_the_recorded_board() {
        let d = tempfile::tempdir().unwrap();
        let f = crate::link::runtime_file(d.path());
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(
            &f,
            r#"{"socket":"/s","workspace":"w1","session":"default","board_pane":"w1:p2"}"#,
        )
        .unwrap();
        let alive = |b: &str| b == "w1:p9";
        // The recorded board is gone: open a new one and record it.
        assert_eq!(
            board_open(crate::link::board_pane(d.path()), alive),
            BoardOpen::Open
        );
        record_board_pane(d.path(), "w1:p9").unwrap();
        let rt = runtime(d.path()).unwrap();
        assert_eq!(rt["socket"], "/s");
        assert_eq!(rt["workspace"], "w1");
        assert_eq!(rt["session"], "default");
        // The next `tab new board` reuses it instead of a second orchestrator.
        assert_eq!(
            board_open(crate::link::board_pane(d.path()), alive),
            BoardOpen::Reuse("w1:p9".into())
        );
        assert_eq!(board_open(None, alive), BoardOpen::Open);
    }

    #[test]
    fn each_kind_runs_the_command_up_uses() {
        let exe = Path::new("/bin/jonggrang");
        let root = Path::new("/repo");
        let l = |k| launch(k, exe, root).unwrap();
        assert_eq!(
            l("files"),
            (
                "files".into(),
                "exec /bin/jonggrang --root /repo files --here".into()
            )
        );
        assert_eq!(l("git").1, "exec /bin/jonggrang --root /repo git --here");
        assert_eq!(
            l("changes").1,
            "exec /bin/jonggrang --root /repo files --here --changes"
        );
        assert_eq!(
            l("issues"),
            (
                "issues".into(),
                "exec /bin/jonggrang --root /repo files --here --issues".into()
            )
        );
        assert_eq!(
            l("board"),
            ("board".into(), "exec /bin/jonggrang board".into())
        );
        assert!(launch("shell", exe, root).is_err());
        assert!(launch("rm -rf", exe, root).is_err());
    }
}
