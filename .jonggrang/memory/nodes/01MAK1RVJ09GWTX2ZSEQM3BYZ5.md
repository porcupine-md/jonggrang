---
id: 01MAK1RVJ09GWTX2ZSEQM3BYZ5
kind: fact
title: 'Docs layout: README is a short front page; details in docs/ topic pages; AGENTS.md only, no CLAUDE.md'
about:
- README.md
- docs/**
- AGENTS.md
- CLAUDE.md
links: []
supersedes:
- 01MAK1QBNDE1W0MK60M16BZJ1X
by:
  agent: a11
  task: docs-restructure-2
  branch: master
created: 2026-12-24T03:33:30Z
---

docs/README.md is the index. Topic pages: guide, teams, keybindings, branches, remote, files-and-git, guards, memory, commands (+report), e2e, update, release; dev pages architecture, roadmap, validation, threat-model (moved from repo root). Root keeps README, AUTHORS, LICENSE, AGENTS.md. Do not add CLAUDE.md: Claude Code reads AGENTS.md only when no CLAUDE.md exists, so a CLAUDE.md would shadow it.
