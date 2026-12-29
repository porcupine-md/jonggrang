---
id: 01MAZRTX5D384YQP4KQKT95KP6
kind: gotcha
title: A Bash heredoc containing the text jonggrang/<brace>k<brace>/1 is denied by a credential-store hook
about:
- crates/**
links: []
supersedes: []
by:
  agent: a56
  task: sdk-core
  branch: master
created: 2026-12-29T02:07:28Z
---

The bot credential guard pattern-matches paths like jonggrang/{k}/1 in shell commands. Write such source with the Write tool instead of a heredoc.
