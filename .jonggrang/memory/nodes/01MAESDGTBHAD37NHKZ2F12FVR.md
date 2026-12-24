---
id: 01MAESDGTBHAD37NHKZ2F12FVR
kind: convention
title: Agent commit convention
about:
- crates/jg-hook/src/security.rs
- crates/jg-core/src/lib.rs
- crates/jg-view/src/gitdata.rs
links: []
supersedes: []
by:
  branch: master
created: 2026-12-22T11:50:33Z
---

task_done commits are made by jonggrang: subject '<task>: <title>', the goal as body, trailers Jonggrang-Task, Jonggrang-Agent and Co-authored-by: jonggrang-dev <koko@jonggrang.dev> (override with $JONGGRANG_COAUTHOR); the Git view labels commits from these trailers. Commits an agent makes itself through Bash with a Co-authored-by trailer must have Context:, What:, Why:, Tradeoff:, Caveats: lines ('none' when N/A) or the commit-convention hook blocks them. Human commits pass unchecked.
