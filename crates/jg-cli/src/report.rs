//! `jonggrang report`: a session report (tasks, times, gate failures,
//! commits). Scaffold only: task `session-report` fills in [`ReportArgs`]
//! and [`run`]; main.rs only dispatches here, so the filling task edits
//! this file only.
use crate::project::Project;

/// Options of `jonggrang report`.
#[derive(clap::Args, Debug, Default, Clone)]
pub struct ReportArgs {}

/// Print the report (`json`: the global `--json` flag). Not yet written.
pub fn run(_p: &Project, _args: &ReportArgs, json: bool) -> anyhow::Result<()> {
    if json {
        println!("{}", serde_json::json!({"report": null, "note": "not yet"}));
    } else {
        println!("not yet");
    }
    Ok(())
}
