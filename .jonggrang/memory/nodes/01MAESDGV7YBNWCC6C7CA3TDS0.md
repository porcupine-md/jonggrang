---
id: 01MAESDGV7YBNWCC6C7CA3TDS0
kind: fact
title: Workers run without permission prompts
about:
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  branch: master
created: 2026-12-22T11:50:33Z
---

up starts claude with --dangerously-skip-permissions and answers its startup dialogs; jonggrang's hooks are the guardrails. `jonggrang up --ask` opts out.
