---
id: 01MB6DWWNRTQS0MFZJWXR20HQ5
kind: fact
title: 'A peer proxy can read status done before its result: task_event and task_result are separate envelopes'
about:
- crates/jg-cli/src/peer/**
- crates/jg-core/src/peertask.rs
links: []
supersedes:
- 01MB6DEBC7CHAZFSS8X4VN7D5P
by:
  agent: a98
  task: flaky-peer-attach-tests
  branch: master
created: 2026-12-31T16:11:00Z
---

jg-core peertask.rs peer_task_update applies task_event(done) and then task_result separately (task_result is still applied after the status is final). Readers and tests must wait for result.is_some(), not just status == done. The lead's offer notification is also written after the offer row is stored. Verified: peer test 20/20 at load avg ~41 (32 busy loops on 32 cores) after the fix; before it, 1/10 failed on the lead-message race.
