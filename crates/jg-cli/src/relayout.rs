//! `jonggrang layout <tab> <preset> [--save]` (later task). Stub for now.
use crate::project::Project;

/// Re-arrange `tab`'s panes into `preset`; `save` also writes it to jonggrang.yaml.
pub fn run(
    _p: &Project,
    _tab: &str,
    _preset: &str,
    _save: bool,
    _json: bool,
) -> anyhow::Result<i32> {
    anyhow::bail!("`jonggrang layout` is not implemented yet")
}
