---
id: 01MAF4S1TT7R9N43TDVTNR9DTA
kind: convention
title: lease_release drops whole lease globs only and refuses ones holding files the task already touched
about:
- crates/jg-core/src/leasereq.rs
- crates/jg-mcp/src/tools_lease.rs
links: []
supersedes: []
by:
  agent: a4
  task: lease-requests
  branch: master
created: 2026-12-22T15:09:05Z
---

release_lease removes every lease glob of the current task that the given glob covers (equal, or the lease glob matched as a path). A glob inside a broader lease glob is refused, naming that glob. Touched files (bases rows) must stay leased so finish() can commit them. Open requests whose path the task no longer leases become 'granted'. Requests whose holder lost the lease some other way are closed lazily by lease_requests().
