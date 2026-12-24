---
id: 01MAK1QBNCCJ8HR684CRCTMCFM
kind: convention
title: Every behaviour/command/flag/config/keybinding/install change must update docs/ and the README in the same task
about:
- crates/**
- candi/**
- install.sh
- scripts/**
- .github/**
- README.md
- docs/**
- jonggrang.yaml
links: []
supersedes: []
by:
  agent: a11
  task: docs-restructure
  branch: master
created: 2026-12-24T03:32:41Z
---

Standing owner rule (AGENTS.md): a change that adds or changes behaviour, a command, a flag, config, a keybinding or the install/release flow updates the matching docs/ page and, when user-facing, README.md in the same task/commit. A task is not done while its docs are stale. New topics get a new docs/ page linked from docs/README.md and the README Documentation index. README stays <=250 lines; check links with python3 .jonggrang/check-doc-links.py.
