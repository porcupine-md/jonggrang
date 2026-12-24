---
id: 01MAKZGGNJMX0GFC7P7D822FDN
kind: decision
title: candi agent.start types commands over 512 bytes via a self-deleting launcher script
about:
- candi/src/app/agents.rs
- candi/src/platform/agent_launcher.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a11
  task: agent-start-long-line
  branch: master
created: 2026-12-24T12:13:14Z
---

platform/agent_launcher.rs::launch_line: the inline line is used up to MAX_INLINE_LAUNCH_BYTES (512); past that the argv goes into a 0700 script in $TMPDIR/candi-launch-<uid>/ (dir must be 0700 and owned by the user) and the shell gets `sh '<path>'`. The script runs `rm -f -- "$0"` then `exec <argv>`. Reason: Darwin MAX_CANON is 1024 and the env-scrub wrapper plus the skill prompt already pass it. Call LaunchLine::discard() on every error path after it is built.
