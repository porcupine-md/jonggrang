---
id: 01MAWWJSJKZNFFMH1D883DKEG3
kind: gotcha
title: 'Board and viewers run under exec: stopping them closes the pane'
about:
- crates/jg-cli/src/agentcmd/revive.rs
links: []
supersedes: []
by:
  agent: a50
  task: agent-revive
  branch: master
created: 2026-12-27T23:15:13Z
---

A forced restart of a running board reopens it via placement::reset::run; a viewer pane that closed must be reopened by hand. Agents keep their shell after the harness quits.
