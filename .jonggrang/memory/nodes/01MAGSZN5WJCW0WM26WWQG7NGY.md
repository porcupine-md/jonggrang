---
id: 01MAGSZN5WJCW0WM26WWQG7NGY
kind: convention
title: '`jonggrang clone` stdout line `clone <name>: workspace <ws> in session <s>` is parsed by the candi menu'
about:
- crates/jg-cli/src/clone.rs
- candi/src/client/shell/jonggrang.rs
links: []
supersedes: []
by:
  agent: a11
  task: clone-into-workspace
  branch: master
created: 2026-12-23T06:38:56Z
---

candi/src/client/shell/jonggrang.rs clone_workspace() reads it to send workspace.focus after "New clone…" (jonggrang.exec cannot pass --json: allowlist in candi/src/api/schema/jonggrang.rs). Keep the line format in sync.
