---
id: 01MB4WF5SDQHC1J7CVK06K0GM3
kind: gotcha
title: 'Relaunching an agent in the pane it just quit in: candi says agent_name_taken, then agent_pane_busy for up to 60s'
about:
- crates/jg-cli/src/orchestrate.rs
- crates/jg-cli/src/agentcmd/revive.rs
- candi/src/app/agents.rs
links: []
supersedes: []
by:
  agent: a75
  task: resume-fallback-fix
  branch: master
created: 2026-12-31T01:47:10Z
---

candi keeps the quit agent's name on the pane and its managed launch stays pending (busy, rename refused with agent_launch_pending) until the 60s agent.start deadline; agent.start's name-conflict check does not exclude the target pane. Use orchestrate::restart_in_pane (falls back to candi_name's project-prefixed name, retries busy 70s) instead of start_when_shell_ready for same-pane relaunches.
