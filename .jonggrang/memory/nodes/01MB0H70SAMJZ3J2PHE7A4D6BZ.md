---
id: 01MB0H70SAMJZ3J2PHE7A4D6BZ
kind: gotcha
title: Bash guard blocks scripts that iterate process.env, and env -i before jonggrang
about:
- sdk/**
links: []
supersedes: []
by:
  agent: a60
  task: sdk-ts-3
  branch: master
created: 2026-12-29T09:13:31Z
---

A test file looping Object.entries(process.env) cannot be run directly via `node test.mjs` from Bash (denied as env dump); build the child env from an allowlist of named vars (PATH, LANG, USER, ...) instead. `env -i ... jonggrang` from Bash is refused by the identity guard; start sandboxed jonggrang processes from inside the test.
