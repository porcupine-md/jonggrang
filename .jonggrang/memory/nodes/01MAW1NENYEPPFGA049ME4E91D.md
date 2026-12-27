---
id: 01MAW1NENYEPPFGA049ME4E91D
kind: gotcha
title: 'Pane dialog detection: shell prompts use ❯ too; read the last ❯ line, never the first'
about:
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a47
  task: claude-trust
  branch: master
created: 2026-12-27T15:24:49Z
---

Many shell prompts (pure, starship, p10k) draw ❯. The line that launched the agent sits above Claude's inline dialog, so the first ❯ on screen is the prompt. orchestrate::highlighted_option takes the last ❯ line, and an empty key list means 'not drawn yet, press nothing'.
