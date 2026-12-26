---
id: 01MAQWZ7FM7M1FGAVR94A0DKKX
kind: gotcha
title: Bot gh/glab must go through forge::Cli (bot::bot_cli), never set GH_CONFIG_DIR on jonggrang's own env
about:
- crates/jg-cli/src/bot.rs
- crates/jg-cli/src/forge.rs
- crates/jg-cli/src/forge/**
- crates/jg-hook/src/botcreds.rs
links: []
supersedes: []
by:
  agent: a15
  task: bot-core
  branch: master
created: 2026-12-26T00:45:48Z
---

Cli carries env to set and to remove only on the child process: GH_CONFIG_DIR/GLAB_CONFIG_DIR set, user tokens (GH_TOKEN, GITLAB_TOKEN …) removed. Setting them process-wide would leak into agent panes. The hook (jg_hook::botcreds) denies any agent path, command or script naming ~/.config/jonggrang/bot, and orchestrate::SECRET_PATTERNS scrubs GH_* and GLAB_CONFIG_DIR from panes.
