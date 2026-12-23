---
id: 01MAJ64MBNRYKA65KHKAW863J9
kind: decision
title: Review prompts dedup per reviewer idle period, not forever
about:
- crates/jg-cli/src/reviewflow.rs
links: []
supersedes: []
by:
  agent: a11
  task: reviewer-idle-nudge
  branch: master
created: 2026-12-23T19:30:36Z
---

reviewflow::State.periods: a (reviewer, task, rev) prompt holds until a reset event (review.claimed/approved, task.rejected rejected_by, agent.registered/restarted/started/stopped), the reviewer is seen busy/claiming, or it was seen working and REPROMPT_AFTER (300s) passed. A permanent dedup previously blocked the reviewer forever after one lost prompt, and blocked every task behind it, because plan() takes the oldest lane before checking the dedup. If you add a new event for reviewer activity or restarts, add it to PERIOD_RESETS.
