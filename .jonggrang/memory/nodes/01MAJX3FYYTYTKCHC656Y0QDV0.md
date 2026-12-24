---
id: 01MAJX3FYYTYTKCHC656Y0QDV0
kind: fact
title: 'Real-PTY handoff test pattern: persist::restore tests live_handoff_resumes_background_and_hidden_tab_pane_readers'
about:
- candi/src/persist/restore.rs
- candi/src/server/handoff.rs
links: []
supersedes: []
by:
  agent: a11
  task: handoff-drain-all-panes
  branch: master
created: 2026-12-24T02:11:56Z
---

It restores a snapshot with shells, runs writers via try_send_bytes (exec sh -c loop that also writes a counter file), pauses the readers, duplicates the fds, calls restore_handoff, drains the old registry with preserve_for_handoff, then resumes the new one. Counter files show whether a writer is blocked; numbered lines show whether output was lost. It runs in about 0.9 s.
