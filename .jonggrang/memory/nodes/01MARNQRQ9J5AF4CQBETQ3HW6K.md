---
id: 01MARNQRQ9J5AF4CQBETQ3HW6K
kind: decision
title: 'Stale task_done: newer release, or same release at same/descendant commit; commit from jg-mcp build.rs'
about:
- crates/jg-mcp/src/stale.rs
- crates/jg-mcp/build.rs
- crates/jg-cli/src/runtime.rs
- docs/update.md
links: []
supersedes:
- 01MARMWKW8EQC2YRRYM6HGH581
by:
  agent: a32
  task: stale-binary-warn
  branch: master
created: 2026-12-26T07:58:38Z
---

crates/jg-mcp/build.rs sets JG_BUILD_COMMIT (empty without git) and JG_BUILD_DIRTY; jg_mcp::build_commit_label() feeds `jonggrang --version` = `jonggrang X.Y.Z (<sha>[-dirty], candi …)`. stale::judge parses that (Build::parse), checks ancestry with `git merge-base --is-ancestor` in the ledger root; a release build (no commit) stands for tag v<version>. -dirty never decides. Change the --version format only together with Build::parse.
