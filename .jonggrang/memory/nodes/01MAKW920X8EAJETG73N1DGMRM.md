---
id: 01MAKW920X8EAJETG73N1DGMRM
kind: convention
title: Onboard and up wizards share onboard/nav.rs buttons; screen rows come from tui::areas (row 3 = buttons)
about:
- crates/jg-cli/src/onboard/**
links: []
supersedes: []
by:
  agent: a11
  task: onboard-max-agents-nav-2
  branch: master
created: 2026-12-24T11:16:44Z
---

Both wizards lay out step bar, about, body, buttons, keys via tui::areas. Click hit-testing re-derives the rects from the terminal size, so a layout change must go through areas() or clicks miss. Focus: Option<Button> lives on Onboard/UpWizard; after any key, nav.fix() moves a Back focus to Next on the first step.
