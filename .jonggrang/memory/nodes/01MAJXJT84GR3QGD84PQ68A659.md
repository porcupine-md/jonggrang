---
id: 01MAJXJT84GR3QGD84PQ68A659
kind: decision
title: Post-handoff reader resume is fire-and-forget; the PTY runner reopens the input gate itself
about:
- candi/src/pty/actor/unix.rs
- candi/src/terminal/runtime_registry.rs
- candi/src/server/headless/lifecycle.rs
- candi/src/app/mod.rs
links: []
supersedes:
- 01MAJX3FYW4CVR1W18CN4GWYMZ
by:
  agent: a11
  task: handoff-drain-all-panes
  branch: master
created: 2026-12-24T02:20:18Z
---

PtyIoActorHandle::request_handoff_resume never waits for a reply. RollbackHandoff in the runner sets Running and reopens user_writes.accepting, so a reply nobody waited for, or one that timed out, can no longer leave input refused. Use stalled_handoff_readers() (it reads the mirrored state) to check, and never call the blocking rollback_handoff / set_handoff_reader_paused from the server loop. The watch is cleared when an outgoing handoff starts, so no resume follows its pause.
