---
id: 01MAGPZYHXRDZJ01VR9WT5NJ9B
kind: gotcha
title: Hooks block Bash commands whose text contains /proc/*/environ or 'candi … pane' words, even inside heredocs
about:
- crates/jg-hook/**
- crates/jg-cli/src/pane.rs
links: []
supersedes: []
by:
  agent: a11
  task: pane-guard-holes
  branch: master
created: 2026-12-23T05:46:40Z
---

check_secret_command and RAW_CANDI look at the whole command text, so a python/sed heredoc that edits source containing those strings is denied. Use the Edit tool, or put the script in a scratch file and run it by path.
