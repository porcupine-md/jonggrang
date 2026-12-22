---
id: 01MAFBE2JRJYX9QJ1R92YB115W
kind: gotcha
title: Test automate.rs through tick_at(p, agents, eng, cfg, now), not tick
about:
- crates/jg-cli/src/automate.rs
links: []
supersedes: []
by:
  agent: a6
  task: automations
  branch: master
created: 2026-12-22T17:05:25Z
---

tick loads the team file from p.root and uses the real clock; tick_at takes the rules and the time directly. Background `run` commands are threads: call eng.automate.wait_runs() (cfg(test)) before checking their automation.run event.
