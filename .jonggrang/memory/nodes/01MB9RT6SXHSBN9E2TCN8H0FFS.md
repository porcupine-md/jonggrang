---
id: 01MB9RT6SXHSBN9E2TCN8H0FFS
kind: gotcha
title: Bash guard denies commands containing the bare word `env` (even inside a heredoc/python string)
about:
- docs/**
links: []
supersedes: []
by:
  agent: a117
  task: harness-logged-in-real
  branch: master
created: 2027-01-01T23:19:29Z
---

The secret guard matched a backtick-quoted `env` in a python heredoc that edited docs and refused the whole command. Use the Edit tool for doc text containing that word.
