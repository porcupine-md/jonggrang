//! `jonggrang agent rename <name|id> <new> [--save]`.
use crate::link::candi_at;
use crate::project::Project;
use crate::team::Team;
use anyhow::{bail, Context};
use jg_mcp::rename_and_tell;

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
    let info = rename_and_tell(&p.ledger, &p.inbox, &from, who, new_name, candi.as_ref())
        .with_context(|| format!("rename {who:?}"))?;
    let old = info
        .aliases
        .last()
        .cloned()
        .unwrap_or_else(|| who.to_string());
    if save {
        let mut team = Team::load_or_default(&p.root)?;
        let mut found = false;
        for a in &mut team.agents {
            if a.name == who || a.name == info.name || info.aliases.iter().any(|x| x == &a.name)
            {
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
