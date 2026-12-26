---
id: 01MARM11WH4XATGNZBK4CYDWAM
kind: gotcha
title: summary.rs drops passing-test lines from the tail and generic matching; is_pass_line decides which
about:
- crates/jg-core/src/gate/summary.rs
links: []
supersedes: []
by:
  agent: a31
  task: gate-output-summary
  branch: master
created: 2026-12-26T07:28:45Z
---

Test names often contain 'error' (e.g. `test x_error_path ... ok`), so lines ending '... ok'/'... ignored', PASSED, ✓, '--- PASS' and 'ok  pkg' never count as errors and are left out of the last-40 tail. A new runner whose pass lines look different will flood the generic fallback: extend is_pass_line.
