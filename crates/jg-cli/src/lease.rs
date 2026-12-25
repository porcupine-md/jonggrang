//! `jonggrang lease release`: the lead (or a human) frees leases that no
//! agent will give up, such as those of a done, cancelled or missing task.
//! MCP `lease_release` only gives up the caller's own globs; this frees any.
use crate::project::Project;
use crate::style::*;
use crate::task::print_json;
use clap::Args;
use jg_proto::*;
use serde_json::json;

#[derive(Args, Debug)]
pub struct ReleaseArgs {
    /// Free every lease glob this glob covers (whole lease globs).
    pub glob: Option<String>,
    /// Free the leases of this task (it may be missing from the ledger).
    /// With a glob: only that task's matching leases.
    #[arg(long)]
    pub task: Option<String>,
    /// Show what would be freed and change nothing.
    #[arg(long)]
    pub dry_run: bool,
    /// Also free leases of a claimed, running or waiting task. Its agent
    /// is told.
    #[arg(long)]
    pub force: bool,
}

/// The command that frees every lease of `task`, as doctor prints it.
pub fn release_command(task: &str) -> String {
    format!("jonggrang lease release --task {task}")
}

pub fn release(p: &Project, a: &ReleaseArgs, json: bool) -> anyhow::Result<i32> {
    if a.glob.is_none() && a.task.is_none() {
        anyhow::bail!("lease release: give a glob, --task <id>, or both");
    }
    let me = crate::identity::require_lead(p, None, "lease release")?;
    let freed = p.ledger.free_leases(
        a.glob.as_deref(),
        a.task.as_deref(),
        a.force,
        a.dry_run,
        me.as_deref(),
    )?;
    // A forced release takes files from a live agent: tell it.
    let mut told = Vec::new();
    if a.force && !a.dry_run {
        let names = AgentNames::of(&p.ledger);
        let mut seen: Vec<(&str, &str)> = Vec::new();
        for l in &freed {
            if !seen.contains(&(l.task_id.as_str(), l.holder.as_str())) {
                seen.push((l.task_id.as_str(), l.holder.as_str()));
            }
        }
        for (task, holder) in seen {
            let running = p.ledger.get_task(task).is_ok_and(|t| {
                matches!(
                    t.status,
                    TaskStatus::Claimed | TaskStatus::Running | TaskStatus::Waiting
                )
            });
            if !running {
                continue;
            }
            let globs: Vec<String> = freed
                .iter()
                .filter(|l| l.task_id == task)
                .map(|l| format!("`{}`", l.glob))
                .collect();
            let body = format!(
                "Your task {task} no longer leases {}: freed by `jonggrang lease release --force`. \
                 Stop editing those files. lease_extend asks for them again.",
                globs.join(", ")
            );
            let from = me.as_deref().unwrap_or("jonggrang");
            if p.inbox.send(from, holder, &body).is_ok() {
                told.push(names.name(holder).to_string());
            }
        }
    }
    if json {
        print_json(&json!({ "dry_run": a.dry_run, "freed": freed, "told": told }));
        return Ok(0);
    }
    let names = AgentNames::of(&p.ledger);
    let verb = if a.dry_run { "would free" } else { "freed" };
    println!(
        "{} {verb} {} lease{}",
        if a.dry_run {
            yellow("○")
        } else {
            green("✔")
        },
        freed.len(),
        if freed.len() == 1 { "" } else { "s" }
    );
    for l in &freed {
        println!(
            "  {}  {}  {}",
            l.glob,
            bold(&l.task_id),
            magenta(names.name(&l.holder))
        );
    }
    if !told.is_empty() {
        println!("{}", dim(&format!("told: {}", told.join(", "))));
    }
    Ok(0)
}
