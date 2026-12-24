//! `jonggrang agent rename <name|id> <new> [--save]`.
use crate::link::candi_at;
use crate::project::Project;
use crate::team::Team;
use anyhow::{bail, Context};
use jg_mcp::{rename_and_tell, Renamed};
use jg_proto::Ledger;

/// Rename `who` (id, name or alias). `save` also updates jonggrang.yaml.
pub fn run_with(
    p: &Project,
    who: &str,
    new_name: &str,
    save: bool,
    json: bool,
) -> anyhow::Result<i32> {
    let from = crate::project::agent_opt(None).unwrap_or_else(|| "human".into());
    let candi = candi_at(&p.root);
    let Renamed { info, warning } =
        rename_and_tell(&p.ledger, &p.inbox, &from, who, new_name, candi.as_ref())
            .with_context(|| format!("rename {who:?}"))?;
    if let Some(w) = &warning {
        eprintln!("  ! {w}");
    }
    // The pane title shows the name too; set it now rather than at the
    // board's next refresh.
    if let (Some(h), Some(pane)) = (candi.as_ref(), info.pane_id.as_deref()) {
        let task = p.ledger.current_task(&info.id).ok().flatten();
        let _ = h.set_title(pane, &crate::engine::pane_title(&info, task.as_ref()));
    }
    // Its own tab (placement `tab`) is named after it.
    if let (Ok(r), Some(was)) = (crate::agentcmd::running(p), info.aliases.last()) {
        let team = Team::load_or_default(&p.root)?;
        if crate::placement::of(p, &team, &info) == crate::placement::Placement::Tab {
            if let Ok(Some(t)) = crate::agentcmd::open_tab(&r, was) {
                let _ = r.h.call(
                    "tab.rename",
                    serde_json::json!({"tab_id": t.tab_id, "label": info.name}),
                );
            }
        }
    }
    let old = info
        .aliases
        .last()
        .cloned()
        .unwrap_or_else(|| who.to_string());
    if save {
        let mut team = Team::load_or_default(&p.root)?;
        let mut found = false;
        for a in &mut team.agents {
            if a.name == who || a.name == info.name || info.aliases.iter().any(|x| x == &a.name) {
                a.name = info.name.clone();
                found = true;
            }
        }
        if !found {
            bail!("no agent {who:?} in jonggrang.yaml to update");
        }
        team.save(&p.root)?;
    }
    if json {
        println!(
            "{}",
            serde_json::json!({
                "id": info.id,
                "name": info.name,
                "aliases": info.aliases,
                "warning": warning,
            })
        );
    } else {
        println!(
            "{} is now {} (id {}); messages to the old name still arrive",
            old, info.name, info.id
        );
    }
    Ok(0)
}
