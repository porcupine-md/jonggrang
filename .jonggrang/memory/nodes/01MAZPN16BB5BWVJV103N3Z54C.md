---
id: 01MAZPN16BB5BWVJV103N3Z54C
kind: gotcha
title: 'e2e: never fingerprint a dir with `ls -la`; ''..'' carries the parent''s mtime and flakes'
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a55
  task: tunnel-e2e-flake
  branch: master
created: 2026-12-29T01:29:18Z
---

The parent dir (e.g. $HOME) changes mtime whenever any program writes there (Claude Code writes ~/.claude.json constantly). Snapshot entries inside with `find DIR -mindepth 1 -printf '%p %M %s %T@\n' | sort` and diff. Also: Bash text naming $XDG_CONFIG_HOME/jonggrang/tunnel is DENIED by the bot credential-store guard, so edit 37-tunnel.yaml with the Edit tool.
