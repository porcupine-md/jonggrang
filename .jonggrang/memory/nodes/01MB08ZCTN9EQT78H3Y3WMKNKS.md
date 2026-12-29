---
id: 01MB08ZCTN9EQT78H3Y3WMKNKS
kind: gotcha
title: '`pkill -f <pattern>` inside a Bash tool call kills that call''s own shell'
about:
- '**'
links: []
supersedes: []
by:
  agent: a57
  task: website-docs-sync
  branch: master
created: 2026-12-29T06:49:32Z
---

The pattern also matches the bash -c command line, so the call dies with exit 144 and the rest of the command never runs. Kill by pid (pgrep -af, then kill <pid>).
