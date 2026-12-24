---
id: 01MAKWTQRM5965JGC4594EKDVH
kind: convention
title: 'Onboard focus: Next focused at start; key moves (n/b/s/arrows) return focus to the rows'
about:
- crates/jg-cli/src/onboard/**
links: []
supersedes: []
by:
  agent: a11
  task: onboard-ux-clarity
  branch: master
created: 2026-12-24T11:26:24Z
---

Onboard::new sets focus Some(Next) so ↵ through every step then Apply is the quick path. Moving by key clears focus so ↵ edits the row as before; button presses keep focus. UpWizard::new clears its embedded Onboard's focus. Tests that press 'n' then '\n' expect an edit; tests starting on Checks with '\n' press Next.
