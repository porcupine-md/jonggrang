---
id: 01MAR6D7BFQ7C74N6426CP0WCM
kind: gotcha
title: 'tmux capture-pane trims trailing spaces: e2e regexes must not end a board row with '' '''
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a24
  task: phone-compact
  branch: master
created: 2026-12-26T03:30:44Z
---

Match row ends with `—\n` not `— `. Also the board truncates titles to the column width (e.g. 'Check the board on…' at 46 cols); copy exact text from a capture.
