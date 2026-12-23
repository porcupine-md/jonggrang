---
id: 01MAG6J742SE4XZRXMFZCVYDN8
kind: decision
title: candi removes pane env vars by glob via reserved env keys `=remove` / `=keep`, and agent.start env_remove/env_keep
about:
- candi/src/pane/env_scrub.rs
- candi/src/pane.rs
- candi/src/app/agents.rs
- crates/jg-runtime/**
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a11
  task: env-scrub-candi
  branch: master
created: 2026-12-23T00:59:32Z
---

Pane, tab and workspace creation read space-separated globs from env keys `=remove` and `=keep` (candi/src/pane/env_scrub.rs; validated in app/api/env.rs normalize_launch_env). agent.start wraps argv in `sh -c <script> sh <agent> ...`, which unsets the matches before exec. jg-runtime::EnvScrub produces both forms; jg-cli orchestrate::scrub_env decides the patterns. Patterns allow only [A-Za-z0-9_*] and never a bare `*`, which also keeps them shell-safe.
