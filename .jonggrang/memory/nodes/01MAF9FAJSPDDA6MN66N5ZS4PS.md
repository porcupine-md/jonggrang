---
id: 01MAF9FAJSPDDA6MN66N5ZS4PS
kind: decision
title: 'The board is one agents tab''s board: field, or exactly one kind: board tab, never both'
about:
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a9
  task: t11
  branch: master
created: 2026-12-22T16:31:09Z
---

TabKind::Board is the board TUI full-size; do not set board: on it (only an agents tab may). Validation requires placed+own == 1, and the error still contains "exactly one tab". Agents cannot be assigned to a board tab. up's build_agent_tabs opens it as one unsplit pane; up then runs `jonggrang board` in that pane, same as a split board.
