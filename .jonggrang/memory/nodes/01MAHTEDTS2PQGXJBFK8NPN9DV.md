---
id: 01MAHTEDTS2PQGXJBFK8NPN9DV
kind: fact
title: Product bugs found by e2e scenarios (marked known_fail, need fixes)
about:
- crates/jg-cli/src/placement.rs
- crates/jg-cli/src/compact.rs
- crates/jg-cli/src/clone.rs
- e2e/**
links: []
supersedes: []
by:
  agent: a11
  task: e2e-runner
  branch: master
created: 2026-12-23T16:06:14Z
---

1) e2e/05-placement-order: after two `agent add`s the tabs are [team, worker-2, worker-1, reviewer], not main/workers-by-number/reviewers. sort_tabs runs but the order is wrong (tab.list array = display order; its `number` field is not the position). 2) e2e/10-compact-placed-tab: `compact on` reads only jonggrang.yaml's placement, so after `agent place all --to tab` it hides agents that sit in their own tabs. With placement tab in the file it is correctly a no-op. Also seen, not a scenario: `branch <name> --lead claude` on a team file with no agents started lead + worker-1 (claude) + worker-2 (pi), and branch has no --settle-secs, so with non-ready agents it waits 90s per agent. Once a fix lands, remove the known_fail mark (the runner notes 'passed: drop the mark').
