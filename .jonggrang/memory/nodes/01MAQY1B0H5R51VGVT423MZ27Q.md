---
id: 01MAQY1B0H5R51VGVT423MZ27Q
kind: decision
title: Bot review runs `claude -p --restricted` with fixed args; the PR checkout never picks the command or tools
about:
- crates/jg-cli/src/bot/review.rs
- crates/jg-cli/src/bot/review/**
links: []
supersedes: []
by:
  agent: a16
  task: bot-review
  branch: master
created: 2026-12-26T01:04:26Z
---

bot/review.rs agent_args(): --restricted (ignores user/project/local settings, confines file tools to cwd), --strict-mcp-config, --tools Read,Grep,Glob. Secret env vars (orchestrate::SECRET_PATTERNS minus harness env_allow) and FORGE_ENV are removed. Agent output goes through review::defuse (ci::redact + defused @mentions) before posting. Keep these if you change the runner.
