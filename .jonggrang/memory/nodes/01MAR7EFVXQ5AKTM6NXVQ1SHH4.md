---
id: 01MAR7EFVXQ5AKTM6NXVQ1SHH4
kind: gotcha
title: Building scratch copies of the repo under /tmp hits the per-user /tmp quota (EDQUOT)
about:
- .jonggrang/shots/**
links: []
supersedes: []
by:
  agent: a3
  task: theme-shots
  branch: feat/theme-palette
created: 2026-12-26T03:48:54Z
---

A full jg-cli test build is ~5.6G; with two copies (new + origin/main) /tmp/claude-1001 runs out of quota and Bash output is lost. Put CARGO_TARGET_DIR on the home volume (e.g. ~/.cache/<name>) instead.
