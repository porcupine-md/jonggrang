---
id: 01MAG45QNE5BWADEVK9F82F6GE
kind: decision
title: Env dumps are blocked for everyone; .env via inline interpreter or git show is managed-only
about:
- crates/jg-hook/src/security.rs
- crates/jg-hook/tests/policies.rs
links: []
supersedes: []
by:
  agent: a11
  task: env-guard
  branch: master
created: 2026-12-23T00:17:46Z
---

/proc/*/environ, interpreter env dumps, declare -x/-p, compgen -v/-e and bare env/printenv/set block unmanaged sessions too. .env named in inline interpreter code (-c/-e/-p/heredoc) or in git show/log/diff/cat-file/blame/grep/archive is blocked only for managed agents, so unmanaged sessions keep the v1 git-ignored rule. node --env-file=.env and python3 script.py are allowed because they are not inline code.
