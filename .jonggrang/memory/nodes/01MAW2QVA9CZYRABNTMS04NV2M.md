---
id: 01MAW2QVA9CZYRABNTMS04NV2M
kind: decision
title: Operator candi tools log to the project owning the target workspace (Space::touch)
about:
- crates/jg-mcp/src/operator*.rs
- docs/operator-mcp.md
links: []
supersedes: []
by:
  agent: a47
  task: operator-e2e
  branch: master
created: 2026-12-27T15:43:36Z
---

pane_*/tab_*/workspace_* call sp.touch(op, ws) before op.confirm, so confirmed/denied/no_confirmer show in `jonggrang events`. Cross-project calls (pane_list, events_wait) and pre-resolve refusals stay in operator.ndjson.
