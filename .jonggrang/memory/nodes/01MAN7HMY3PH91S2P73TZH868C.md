---
id: 01MAN7HMY3PH91S2P73TZH868C
kind: gotcha
title: 'candi tests: a peer''s close can arrive late under load; poll nonblocking reads for EOF, never unwrap one read'
about:
- candi/src/platform/ssh_agent.rs
- candi/src/**
links: []
supersedes: []
by:
  agent: a11
  task: candi-ssh-agent-flake
  branch: master
created: 2026-12-24T23:52:54Z
---

PTY tests fork constantly; between fork and exec a child holds copies of every open fd, so a socket another test just closed still looks open for a moment. ssh_agent.rs tests use read_until_closed (retry WouldBlock up to 5 s); wait_until_closed does the same for listeners.
