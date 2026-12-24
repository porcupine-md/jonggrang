---
id: 01MAK35JTFC8XJKNCHNVM3EHWR
kind: gotcha
title: Bash heredocs whose text mentions candi + runtime commands trip the CANDI SCOPE guard
about:
- docs/**
- crates/**
- README.md
links: []
supersedes: []
by:
  agent: a12
  task: onboard-tui
  branch: master
created: 2026-12-24T03:57:56Z
---

A python heredoc editing docs that quoted `jonggrang runtime integration install` was blocked as a raw candi command. Use the Edit tool for docs/source text that names runtime/candi subcommands.
