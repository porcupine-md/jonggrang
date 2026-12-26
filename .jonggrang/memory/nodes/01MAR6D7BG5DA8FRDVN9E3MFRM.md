---
id: 01MAR6D7BG5DA8FRDVN9E3MFRM
kind: convention
title: Take doc screenshots via a scratch e2e scenario run with `e2e run --dir <scratch>`
about:
- scripts/demo/**
- docs/phone.md
- e2e/**
links: []
supersedes: []
by:
  agent: a24
  task: phone-compact
  branch: master
created: 2026-12-26T03:30:44Z
---

The IDENTITY GUARD hook blocks Bash commands that clear the env (env -i) around jonggrang, so hand-made sandboxes fail. Put a scenario in a scratch dir that drives a private tmux (`tmux -S $E2E_SANDBOX/x.sock`) and writes `capture-pane -e -p` to files; render with scripts/demo/frames2cast.py (--redact the user@host prompt AND the bare user@host: colored prompts split it with SGR codes) + agg + uv/Pillow; publish with scripts/demo/publish-blobs.sh.
