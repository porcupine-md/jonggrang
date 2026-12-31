---
id: 01MB4WF5SE8KRRSBXCB4RXC1JJ
kind: convention
title: settle(.., resuming) counts harness 'session not found' messages as exits only for resumed launches
about:
- crates/jg-cli/src/orchestrate.rs
- crates/jg-cli/src/agentcmd/resume.rs
links: []
supersedes: []
by:
  agent: a75
  task: resume-fallback-fix
  branch: master
created: 2026-12-31T01:47:10Z
---

Pass resuming=true when the launch args resume a session, and count seen_exits with launch_exits(text, resuming) using the same flag. The phrases live in agentcmd::resume::RESUME_FAILURES (claude 'No conversation found', codex 'No saved session', opencode/pi 'session not found' / 'session file not found').
