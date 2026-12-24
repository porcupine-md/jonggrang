---
id: 01MAG45QNDXZ9DPREQ1RBVH6WP
kind: convention
title: 'Bash guard: match on security::words()/program_at(), never on raw command text'
about:
- crates/jg-hook/src/security.rs
links: []
supersedes: []
by:
  agent: a11
  task: env-guard
  branch: master
created: 2026-12-23T00:17:46Z
---

security.rs normalises shell words (strip quotes/backslashes, basename of program, drop redirections) via words() and finds the real program past wrappers and env -u X FOO=1 via program_at(). New Bash checks should reuse these, not add literal forms: e""nv, \env, /usr/bin/env and command env must all resolve to `env`.
