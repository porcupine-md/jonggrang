---
id: 01MAF62S8AQQT84G8XVJKTQH23
kind: decision
title: 'Autoscale semantics: starting workers are supply, one add per round, stops only with an empty worker queue'
about:
- crates/jg-cli/src/autoscale.rs
- crates/jg-cli/src/team.rs
links: []
supersedes: []
by:
  agent: a5
  task: autoscale
  branch: master
created: 2026-12-22T15:31:52Z
---

decide(): demand = ready worker-role tasks whose paths are disjoint from each other and from current leases (queue order); supply = workers idle (candi idle/done, pane alive, no task) or `starting` (kickoff pending: will take work, never stopped). Harness: a task's `agent` wins even outside the mix; otherwise the mix's kind with fewest live workers, tie = next in turn after the last pick. Stops only when no worker task is ready at all (a lease-blocked ready task keeps workers), idle >= idle_secs, longest idle first, floor min_workers over live workers, never hidden/starting/task holders. One add per round (MAX_ADDS_PER_ROUND) since agent add blocks on the new shell.
