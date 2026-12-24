---
id: 01MAM044ZNEAVAGD8JVWMBRYCP
kind: gotcha
title: Onboard tests reach the SPEC text box via the picker's Custom… (custom() helper in tui/tests.rs)
about:
- crates/jg-cli/src/onboard/tui/tests.rs
- crates/jg-cli/src/onboard/up/tests.rs
links: []
supersedes: []
by:
  agent: a12
  task: onboard-harness-picker
  branch: master
created: 2026-12-24T12:23:58Z
---

↵ on Lead/Worker/Reviewer no longer opens o.editing directly; tests that need the text box call custom(&mut o) (↵, ↵, select last entry, ↵). The picker highlights the row's current entry, so key sequences depend on the current value.
