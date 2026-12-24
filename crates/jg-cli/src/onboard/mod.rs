//! `jonggrang onboard` (alias `setup`): the guided setup, re-runnable any
//! time. On a terminal a full-screen wizard ([`tui`]) walks six steps:
//! 1 Checks ([`checks`]) 2 Harnesses 3 Team 4 Integrations 5 Preferences
//! 6 Summary. Every step starts from what is there (the global team file,
//! candi's config.toml, candi's integrations) and can be changed or skipped
//! (skip keeps it); the Summary shows the diff of every file that would
//! change, and only `w` there writes ([`model::apply`]).
//!
//! Without a terminal, or with `--yes` / `--print` / `--json`, it is the
//! flag-driven `setup` of before ([`crate::globalsetup`]); `--check` prints
//! the machine check only.
pub mod candi_cfg;
pub mod checks;
pub mod model;
pub mod nav;
pub mod tui;
pub mod up;

use crate::wizard::{self, Target, WizardArgs};
use std::io::IsTerminal;

/// `jonggrang onboard` / `jonggrang setup`.
#[derive(clap::Args, Debug, Default)]
pub struct OnboardArgs {
    /// Only check this machine: tools, harnesses (installed, version, how
    /// to install), candi integrations, the global config and PATH (with
    /// --json: as JSON). Exit 1 when a required tool is missing.
    #[arg(long)]
    pub check: bool,
    #[command(flatten)]
    pub team: WizardArgs,
}

/// Read the next terminal event for a wizard. When crossterm cannot set up
/// its input reader (stdin is not a pollable terminal, e.g. the macOS
/// `/dev/tty` alias before `use-dev-tty`), say so plainly instead of the
/// bare "Failed to initialize input reader"; `cmd` is what to run instead.
pub fn read_event(cmd: &str) -> anyhow::Result<ratatui::crossterm::event::Event> {
    ratatui::crossterm::event::read().map_err(|e| {
        anyhow::anyhow!("could not read the terminal ({e}); run `{cmd}` from your shell")
    })
}

/// Turn mouse reporting on (`true`, after `ratatui::init`) or off (before
/// `ratatui::restore`), so the wizards' buttons take clicks. Best effort.
pub fn mouse(on: bool) {
    use ratatui::crossterm::event::{DisableMouseCapture, EnableMouseCapture};
    let mut out = std::io::stdout();
    let _ = if on {
        ratatui::crossterm::execute!(out, EnableMouseCapture)
    } else {
        ratatui::crossterm::execute!(out, DisableMouseCapture)
    };
}

pub fn run(a: OnboardArgs, json: bool) -> anyhow::Result<i32> {
    if a.check {
        return checks::run(json);
    }
    let tty = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    if !tty || a.team.yes || a.team.print || json {
        return crate::globalsetup::run(a.team, json);
    }
    let target = Target::global()?;
    let team = wizard::load(&target)?;
    if let Some(e) = &team.broken {
        eprintln!(
            "{} does not parse ({e}); onboard starts from the template and keeps a .bak",
            target.path().display()
        );
    }
    let candi = match candi_cfg::path() {
        Some(p) => Some(candi_cfg::load(&p)?),
        None => None,
    };
    let report = model::system_report();
    let o = model::Onboard::new(target.path().to_path_buf(), team, candi, report, &a.team)?;
    let Some(changes) = tui::run(o)? else {
        println!("onboard: quit, nothing written");
        return Ok(0);
    };
    let exe = std::env::current_exe()?;
    let mut run = |args: &[&str]| -> anyhow::Result<i32> {
        let st = std::process::Command::new(&exe).args(args).status()?;
        Ok(st.code().unwrap_or(1))
    };
    for line in model::apply(&changes, &mut run)? {
        println!("{line}");
    }
    Ok(0)
}
