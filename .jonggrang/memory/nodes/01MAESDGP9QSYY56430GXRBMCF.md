---
id: 01MAESDGP9QSYY56430GXRBMCF
kind: convention
title: Never touch the user's herdr or druk
about:
- candi/**
- crates/jg-runtime/**
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  branch: master
created: 2026-12-22T11:50:32Z
---

The user runs real herdr (~/.config/herdr, default session) and upstream druk (~/.druk, ~/.config/druk). Forks are fully rebranded (CANDI_* env, ~/.config/candi, candi.sock) and jg-runtime ignores HERDR_*. In tests and live checks: unset HERDR_SOCKET_PATH, use throwaway session names and private tmux sockets, and clean them up.
