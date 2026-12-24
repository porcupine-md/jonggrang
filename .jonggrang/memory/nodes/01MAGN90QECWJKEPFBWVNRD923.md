---
id: 01MAGN90QECWJKEPFBWVNRD923
kind: convention
title: Never type into an agent pane unless jg_runtime::stuck_launch holds (idle/done + launch_pending + detected agent)
about:
- crates/jg-cli/src/engine.rs
- crates/jg-runtime/src/lib.rs
links: []
supersedes: []
by:
  agent: a11
  task: kickoff-after-add
  branch: master
created: 2026-12-23T05:16:40Z
---

pane.send_input (Candi::run_in_pane) bypasses candi's readiness gate. On a blocked pane it answers the dialog; on a bare shell the text runs as a command (backticks execute). Any fallback that types text must check Candi::launch_stuck(pane) first and otherwise wait for the next round.
