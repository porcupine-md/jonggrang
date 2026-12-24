---
id: 01MAJX3FYX7X9148TZTJH2YQW4
kind: convention
title: Actor state changes go through PtyIoActorRunner::set_state so SharedPtyControls mirrors quiesced/closed
about:
- candi/src/pty/actor/unix.rs
links: []
supersedes: []
by:
  agent: a11
  task: handoff-drain-all-panes
  branch: master
created: 2026-12-24T02:11:56Z
---

handoff_stalled reads the mirror without a round trip to the actor thread. Assigning self.state directly in new code would desync it. Runners built literally in tests use SharedPtyControls::default() (not quiesced, not closed).
