---
id: 01MBA2EXSD8S1KE6QFVBEB3QBT
kind: fact
title: Harness repaint sequences on SIGWINCH (pi, Claude Code)
about:
- docs/agent-control.md
- candi/src/app/api/agents.rs
- crates/jg-cli/src/board/promptq.rs
links: []
supersedes: []
by:
  agent: a119
  task: scroll-jump-on-prompt
  branch: master
created: 2027-01-02T02:08:05Z
---

pi full-screen and Claude Code full-screen: alt screen ESC[?1049h, then repaint as ESC[?2026h ESC[2J frame ESC[?2026l. Claude Code main screen (CLAUDE_CODE_NO_FLICKER=0): cursor-up reprint of about a screen of rows. Prompt typing (agent.prompt, promptq, link nudges) causes no repaint; only resizes do. Viewers should use pane.subscribe (never resizes) and present synchronized-output blocks as one frame.
