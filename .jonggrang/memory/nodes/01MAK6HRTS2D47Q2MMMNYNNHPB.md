---
id: 01MAK6HRTS2D47Q2MMMNYNNHPB
kind: gotcha
title: team apply defers stops of busy agents too; `--only` must keep stops
about:
- crates/jg-cli/src/team/**
- crates/jg-cli/src/restale.rs
links: []
supersedes: []
by:
  agent: a11
  task: team-apply-config
  branch: master
created: 2026-12-24T04:57:01Z
---

A busy agent that left the team file goes to plan.later with stop: true and meta team.apply.pending.<id> = stop. The board runs `team apply --only <id>` once it is idle, so only() keeps restart, add, stop and later for that agent. Dropping stops there would leave a deferred stop pending forever.
