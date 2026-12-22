//! `jonggrang agent add|stop` (later tasks). Stubs for now.
use crate::project::Project;

/// Add an agent to the running team (and to jonggrang.yaml with --save).
pub fn add(
    _p: &Project,
    _name: &str,
    _harness: &str,
    _tab: Option<&str>,
    _json: bool,
) -> anyhow::Result<i32> {
    anyhow::bail!("`jonggrang agent add` is not implemented yet")
}

/// Stop a running agent.
pub fn stop(_p: &Project, _who: &str, _json: bool) -> anyhow::Result<i32> {
    anyhow::bail!("`jonggrang agent stop` is not implemented yet")
}
