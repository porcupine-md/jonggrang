---
id: 01MAF7DWQKDXSZG488BCABZ8WF
kind: gotcha
title: Formatting a leased file with earlier tasks' drift pulls their lines into your commit
about:
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: a5
  task: ab-release
  branch: master
created: 2026-12-22T15:55:25Z
---

rustfmt crates/jg-cli/src/tui.rs also reformatted lines left unformatted by board-team-keys and agent-hide. For a release task that is fine; in a feature task run `rustfmt --check` first and only accept your own hunks, or the commit carries other tasks' lines.
