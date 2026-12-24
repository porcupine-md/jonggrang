---
id: 01MAF62S88PJRZ3MPW3FCC2XX3
kind: fact
title: agent add counts toward max_agents every agent that is not gone and has a pane_id
about:
- crates/jg-cli/src/agentcmd.rs
- crates/jg-cli/src/autoscale.rs
links: []
supersedes: []
by:
  agent: a5
  task: autoscale
  branch: master
created: 2026-12-22T15:31:52Z
---

agentcmd::add refuses (without --force) when agents with status != "gone" && pane_id.is_some() number >= max_agents, lead included. autoscale's `room` (max_agents - that count) must use the same rule or add fails with "team is at max_agents". The lead is counted; a worker whose pane was closed externally still counts until something marks it gone.
