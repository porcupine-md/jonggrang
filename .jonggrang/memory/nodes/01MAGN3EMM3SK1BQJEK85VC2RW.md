---
id: 01MAGN3EMM3SK1BQJEK85VC2RW
kind: gotcha
title: Any error in a board round used to kill the board (and close its pane); keep rounds fallible-but-alive
about:
- crates/jg-cli/src/tui.rs
- crates/jg-cli/src/orchestrate.rs
- crates/jg-cli/src/engine.rs
links: []
supersedes: []
by:
  agent: a11
  task: kickoff-after-add
  branch: master
created: 2026-12-23T05:13:37Z
---

tui::event_loop used `engine.tick(p)?` and `gather(..)?`; one failed round (e.g. an old board reading a task status a newer CLI wrote) exited with code 1, candi closed the pane, and kickoffs, wake-ups and nudges stopped silently. Rounds now go through tui::survive (flash + engine.note, keep last state); `watch` does the same. Never reintroduce `?` on per-round work in those loops.
