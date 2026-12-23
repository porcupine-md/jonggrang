---
id: 01MAHKYANK84ST29V4EPTKT37W
kind: gotcha
title: Only a reviewer with focus `security` makes `jonggrang security packet/gate` change the ledger or message the lead
about:
- crates/jg-cli/src/security.rs
links: []
supersedes: []
by:
  agent: a11
  task: security-reviewer
  branch: master
created: 2026-12-23T14:12:35Z
---

Anyone else, including a human or worker testing by hand, gets the gate result printed with 'No ledger change'. Without this rule a test run pages the real lead (happened once while building it). Gate exits: 0 approve, 1 reject, 2/4 tell the lead and never approve, 3 second check (--verdicts, or --no-check which rejects).
