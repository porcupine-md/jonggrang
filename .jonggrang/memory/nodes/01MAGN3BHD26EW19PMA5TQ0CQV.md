---
id: 01MAGN3BHD26EW19PMA5TQ0CQV
kind: decision
title: auto compact forgets a project only after its `jonggrang compact off` succeeded, per endpoint
about:
- candi/src/client/shell/auto_compact.rs
- candi/src/client/shell/jonggrang.rs
links: []
supersedes: []
by:
  agent: a7
  task: auto-compact-endpoints
  branch: master
created: 2026-12-23T05:13:34Z
---

AutoCompact.roots holds CompactRoot{endpoint_id, root, off}. Leaving compact marks all Wanted; the tick sends Wanted ones on the active online endpoint; failures become Failed and are retried on the next activation (endpoint switch or reconnect). JonggrangPurpose::CompactOff carries endpoint+root so finish_jonggrang can call compact_off_finished.
