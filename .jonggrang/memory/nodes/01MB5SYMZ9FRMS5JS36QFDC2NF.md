---
id: 01MB5SYMZ9FRMS5JS36QFDC2NF
kind: gotcha
title: validate_new_task already rejects leading / and .. but a receiver error from peer_task_offered was silently dropped
about:
- crates/jg-core/src/peertask.rs
- crates/jg-link/src/peer.rs
links: []
supersedes: []
by:
  agent: a86
  task: peer-hardening
  branch: master
created: 2026-12-31T10:22:26Z
---

jg-link deliver_task maps an Err from peer_task_offered to AckStatus::UnknownAgent, so the sender never learned why. peer_task_offered now returns Ok(pt) with status refused (queueing task_refuse) for unsafe paths and any validate_new_task failure; only bad JSON or a bad id still errors. Use unsafe_offer_path for path checks on offers (handles ~, drives, backslash, {a,b} alternatives, .git/.jonggrang).
