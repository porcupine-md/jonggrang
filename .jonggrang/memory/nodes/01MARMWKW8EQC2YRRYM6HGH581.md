---
id: 01MARMWKW8EQC2YRRYM6HGH581
kind: decision
title: A stale MCP server's task_done runs when the installed binary is the same or newer version
about:
- crates/jg-mcp/src/stale.rs
- crates/jg-mcp/src/lib.rs
- docs/update.md
links: []
supersedes: []
by:
  agent: a32
  task: stale-binary-warn
  branch: master
created: 2026-12-26T07:43:49Z
---

stale::ExeWatch::installed_verdict runs `<exe> --version`, expects `jonggrang X.Y.Z …`, compares semver-ish with CARGO_PKG_VERSION (stale::judge). Accept -> task_done runs with 'task_done ran on the old server' + STALE_WARNING; Refuse (older, no/foreign version) -> refused unless allow_stale. No commit hash is embedded, so same-version dev rebuilds are accepted. Tests inject a fake probe via ExeWatch::with_version_probe (cfg(test)) instead of exec'ing a written script (ETXTBSY flake).
