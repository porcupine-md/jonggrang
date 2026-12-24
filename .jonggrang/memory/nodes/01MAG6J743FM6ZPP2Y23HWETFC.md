---
id: 01MAG6J743FM6ZPP2Y23HWETFC
kind: gotcha
title: 'Candi::call retries invalid_env once with blanks: older running servers reject `=` keys'
about:
- crates/jg-runtime/**
links: []
supersedes: []
by:
  agent: a11
  task: env-scrub-candi
  branch: master
created: 2026-12-23T00:59:32Z
---

A candi server started from an older build refuses the reserved `=remove` key. jg-runtime's Candi::call catches invalid_env, takes the reserved keys out and sets matching names from this process's environment to "" (blank_instead_of_remove). agent.start fields are ignored by old servers (no deny_unknown_fields), so there is no rc-file scrub until the server restarts.
