---
id: 01MAGN3EMNZ564Y1W1WBZMT9TB
kind: gotcha
title: candi advanced managed launches only on agent.get or state change; now also every server-loop pass
about:
- candi/src/app/**
- candi/src/server/headless.rs
- candi/src/terminal/state.rs
links: []
supersedes: []
by:
  agent: a11
  task: kickoff-after-add
  branch: master
created: 2026-12-23T05:13:37Z
---

TerminalState::reconcile_managed_agent_at was called only from agent.get and from agent state updates. A launch whose agent went idle inside the 3 s settle delay stayed launch_pending in agent.list and agent.prompt until someone called agent.get. App::reconcile_due_managed_agents (app/agents.rs) now runs in the headless loop next to expire_due_metadata.
