---
id: 01MAQ0WG298GPJA31ST5M0N0MW
kind: decision
title: 'Shared hot files are handed off with lease_release {glob, commit: true} (partial commit), not shared leases'
about:
- crates/jg-core/src/leases_park.rs
- crates/jg-core/src/leasereq.rs
- crates/jg-mcp/src/tools_lease.rs
- docs/guards.md
links: []
supersedes: []
by:
  agent: a11
  task: hot-file-patch-handoff
  branch: master
created: 2026-12-25T16:34:59Z
---

The holder commits its change to the touched files under the glob as '<id> (partial): <title>' with a Jonggrang-Partial: true trailer, no gate. The files leave its touched list (bases rows deleted), then the globs are released. It is refused when a file's recorded base differs from HEAD, because that change is not the task's. If the task edits the file again later, the new base is recorded and the change goes into its final commit. See docs/guards.md 'Hand off a touched file'.
