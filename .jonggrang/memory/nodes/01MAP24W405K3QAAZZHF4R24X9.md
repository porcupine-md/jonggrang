---
id: 01MAP24W405K3QAAZZHF4R24X9
kind: gotcha
title: 'Lead-only CLI commands skip the identity resolver: task add has no role check, task cancel trusts --agent'
about:
- crates/jg-cli/src/task.rs
- crates/jg-cli/src/identity.rs
- crates/jg-hook/src/security.rs
- docs/threat-model.md
links: []
supersedes: []
by:
  agent: a13
  task: threat-model-update
  branch: master
created: 2026-12-25T07:37:47Z
---

Only `jonggrang mcp` and `jonggrang pane` use crates/jg-cli/src/identity.rs resolve. task.rs cancel uses project::agent_opt (flag or JG_AGENT), and TaskCmd::Add checks no role. The hook's identity guard checks env changes, not --agent flags. Documented in docs/threat-model.md W2/I12 until fixed.
