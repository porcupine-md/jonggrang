---
id: 01MB8C9AQ99DZM9R280JAYM6DX
kind: fact
title: 'e2e tty_log.py can put a screen on the worker pane: write $TTY.screen (atomically, via a temp file + mv)'
about:
- e2e/tty_log.py
- e2e/52-agent-conversation.yaml
links: []
supersedes: []
by:
  agent: a108
  task: needs-input-options
  branch: master
created: 2027-01-01T10:21:19Z
---

It prints 50 blank lines, then the file's contents, and removes the file; an empty file blanks the pane. agent-conversation uses it to show a synthetic 4-row Bash prompt and the trust dialog to the board's pane scan.
