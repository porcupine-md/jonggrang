---
id: 01MAFAA5NHBXMBQBM8MFV66QMF
kind: decision
title: agent add reuses gone agents first; relaunch() is shared by add-reuse and restart
about:
- crates/jg-cli/src/agentcmd.rs
- crates/jg-cli/src/autoscale.rs
- crates/jg-mcp/src/tools_agent.rs
links: []
supersedes: []
by:
  agent: a6
  task: t13
  branch: master
created: 2026-12-22T16:45:49Z
---

agentcmd::reusable() picks: explicit --name of a gone agent (role/harness must match, else error), else with team.reuse_gone the lowest name-number gone agent of role (+harness if given, +home tab if --tab) with no current task. rejoin() runs relaunch() and prints reused: true; new adds print reused: false. --harness is Option now: None means any harness for reuse, claude for a new agent.
