---
id: 01MAJX3FYW4CVR1W18CN4GWYMZ
kind: gotcha
title: PtyIoActorHandle::rollback_handoff that times out leaves user input refused for good
about:
- candi/src/pty/actor/unix.rs
- candi/src/terminal/runtime_registry.rs
- candi/src/server/headless/lifecycle.rs
links: []
supersedes: []
by:
  agent: a11
  task: handoff-drain-all-panes
  branch: master
created: 2026-12-24T02:11:56Z
---

accepting is set back to true only when the rollback reply arrives within 1 s. The runner may apply the rollback later, but the gate stays closed. Use handoff_stalled() (quiesced || !accepting, unless released/exited) and retry set_handoff_reader_paused(false), which is idempotent. The HandoffReaderWatch does this for 30 s after an import.
