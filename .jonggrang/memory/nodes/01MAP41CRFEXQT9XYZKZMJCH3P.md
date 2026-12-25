---
id: 01MAP41CRFEXQT9XYZKZMJCH3P
kind: decision
title: 'Stuck leases of any task: `jonggrang lease release` (lead/human), via SqliteLedger::free_leases'
about:
- crates/jg-core/src/leasereq.rs
- crates/jg-cli/src/lease.rs
- crates/jg-cli/src/doctor.rs
links: []
supersedes: []
by:
  agent: a11
  task: lease-release-cli
  branch: master
created: 2026-12-25T08:10:51Z
---

free_leases(glob, task, force, dry_run, actor) is the only path that deletes another task's leases. It refuses claimed, running or waiting tasks without force, emits lease.freed, and closes stale lease requests. Doctor's stuck_fix prints lease::release_command(task) for done, approval, cancelled and missing tasks.
