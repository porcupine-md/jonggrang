//! `jonggrang onboard`: the guided first-run (and re-run) setup. Step 1,
//! the machine check, lives in [`checks`]; the TUI comes later.
pub mod checks;

/// `jonggrang onboard` arguments.
#[derive(clap::Args, Debug, Default)]
pub struct OnboardArgs {
    /// Only print the dependency and harness check (with --json: as JSON),
    /// exit 1 when a required tool is missing.
    #[arg(long)]
    pub check: bool,
}

pub fn run(a: OnboardArgs, json: bool) -> anyhow::Result<i32> {
    // Until the TUI lands, both forms print the check.
    let _ = a.check;
    checks::run(json)
}
