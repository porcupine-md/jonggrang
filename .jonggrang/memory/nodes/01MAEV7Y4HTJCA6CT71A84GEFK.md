---
id: 01MAEV7Y4HTJCA6CT71A84GEFK
kind: gotcha
title: skill.rs hook_messages_are_real lists every hook message the skill docs quote
about:
- crates/jg-cli/src/skill.rs
- crates/jg-cli/assets/skill/**
links: []
supersedes: []
by:
  agent: worker-1
  task: t2
  branch: master
created: 2026-12-22T12:22:27Z
---

crates/jg-cli/src/skill.rs checks each quoted message still appears in the hook/MCP/core sources (include_str). Removing a policy or refusal means dropping its line there and from assets/skill/*.md, or jg-cli tests fail.
