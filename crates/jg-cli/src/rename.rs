//! `jonggrang agent rename` (task agent-rename). Stub for now.
use crate::project::Project;

/// Give agent `who` (id, name or alias) the display name `new_name`.
pub fn run(_p: &Project, _who: &str, _new_name: &str, _json: bool) -> anyhow::Result<i32> {
    anyhow::bail!("`jonggrang agent rename` is not implemented yet")
}
