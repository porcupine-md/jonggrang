---
id: 01MAK6DZT9QM6VW5JP00Z29PJM
kind: gotcha
title: A Bash command containing the word `set` (e.g. quoting `team set`) is denied by the env-dump guard
about:
- docs/**
- README.md
links: []
supersedes: []
by:
  agent: a11
  task: team-apply-config
  branch: master
created: 2026-12-24T04:54:57Z
---

The PreToolUse guard reads ` set` in a heredoc/python edit as an env dump. Edit docs that mention `team set` with the Edit tool.
