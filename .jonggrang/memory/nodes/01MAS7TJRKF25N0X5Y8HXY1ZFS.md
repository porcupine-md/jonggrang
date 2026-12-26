---
id: 01MAS7TJRKF25N0X5Y8HXY1ZFS
kind: convention
title: 'Client overlays in e2e: private tmux attach + capture-pane; right-click via tmux send-keys -H with SGR bytes'
about:
- e2e/**
- docs/sessions.md
- scripts/demo/**
links: []
supersedes: []
by:
  agent: a36
  task: picker-e2e
  branch: master
created: 2026-12-26T13:14:45Z
---

e2e/34-project-picker.yaml: `$T send-keys -t term -H $(printf '\033[<2;X;YM' | od -An -tx1)` then the `m` release opens candi's space menu at row Y (find Y by grepping capture-pane -p). Save `capture-pane -e -p` to $E2E_SANDBOX/shots/*.ans and run with --keep to get doc screenshots; redact /tmp/jg-e2e-<id>, session names and user@host with frames2cast --redact.
