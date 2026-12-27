---
id: 01MAWWJSJMHPP92YN1NDJ13B72
kind: gotcha
title: Hooks deny Bash commands containing 'identity' or raw candi pane text, heredocs included
about:
- crates/**
links: []
supersedes: []
by:
  agent: a50
  task: agent-revive
  branch: master
created: 2026-12-27T23:15:13Z
---

Use Read/Edit/Write for crates/jg-hook/src/identity.rs and for heredocs whose text mentions candi pane commands (the candi-scope guard matches heredoc content too).
