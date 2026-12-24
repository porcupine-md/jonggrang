---
id: 01MAG5HM7PK8XKA688VTZ3BJS5
kind: decision
title: '`up` reuses the runtime.json session while its server is alive; otherwise it uses the per-project default'
about:
- crates/jg-cli/src/runtime.rs
- crates/jg-cli/src/orchestrate.rs
links:
- 01MAG5FEX7TAT40PA8C4VPSJ0J
supersedes: []
by:
  agent: a11
  task: project-session
  branch: master
created: 2026-12-23T00:41:44Z
---

runtime::up_session order: --session > $CANDI_SESSION > recorded session that answers (Candi::for_session ok) > default_session(root, true). The default closure is lazy because it writes a claim file. This keeps a running team from being duplicated after the switch away from the shared `jonggrang` session.
