---
id: 01MB4Q6FSZ8S88STNBJ6K14SZX
kind: convention
title: Resume decisions go through agentcmd::resume::decide; argv through resume_argv
about:
- crates/jg-cli/src/agentcmd/resume.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a73
  task: agent-auto-resume
  branch: master
created: 2026-12-31T00:15:02Z
---

decide() owns the safety rules: own session only, same root, not root, not too_full (restart_fresh_above), not already running (ps), not taken twice in one up. up's plan_resumes and agent restart --resume both use resume_argv. Add a new harness in jg-hook resume::RESUMABLE + session_ref and in resume_argv.
