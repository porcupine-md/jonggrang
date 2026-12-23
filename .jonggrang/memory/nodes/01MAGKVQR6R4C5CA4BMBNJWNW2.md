---
id: 01MAGKVQR6R4C5CA4BMBNJWNW2
kind: gotcha
title: Running cargo fmt on jg-cli reformats unrelated files; don't let that churn into a task commit
about:
- crates/jg-cli/**
links: []
supersedes: []
by:
  agent: a11
  task: compact-cli
  branch: master
created: 2026-12-23T04:51:56Z
---

Several jg-cli files (orchestrate.rs, remote.rs, skill.rs, task.rs, team.rs, tests/cli.rs, tests/remote.rs) are not rustfmt-clean at HEAD. `cargo fmt -p jg-cli` rewrites them and task_done would commit that churn. Run rustfmt only on the files you touched (rustfmt --edition 2021 <file>).
