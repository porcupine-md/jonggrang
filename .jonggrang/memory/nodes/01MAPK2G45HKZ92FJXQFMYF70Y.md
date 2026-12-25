---
id: 01MAPK2G45HKZ92FJXQFMYF70Y
kind: decision
title: '`link send lead` resolves to the team''s lead by role when no agent is named lead'
about:
- crates/jg-cli/src/link.rs
links: []
supersedes: []
by:
  agent: a6
  task: diff-review-to-lead
  branch: master
created: 2026-12-25T12:33:35Z
---

Diff reviews go to the lead found by role (link::lead_name); without a registered lead they are stored for 'lead'. The sender is $JG_AGENT, else 'human'; never spoofed.
