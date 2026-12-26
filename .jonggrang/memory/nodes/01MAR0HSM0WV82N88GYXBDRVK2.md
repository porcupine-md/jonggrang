---
id: 01MAR0HSM0WV82N88GYXBDRVK2
kind: convention
title: 'Fake gh for bot scenarios: gh gets literal {owner}/{repo} in api paths; match those in the fake''s case patterns'
about:
- e2e/*bot*.yaml
links: []
supersedes: []
by:
  agent: a19
  task: bot-e2e-2
  branch: master
created: 2026-12-26T01:48:23Z
---

The bot calls `gh api 'repos/{owner}/{repo}/...'` and leaves gh to fill the placeholders, so a fake gh sees the braces verbatim. e2e/32-bot.yaml keeps the fake (comments.log as `N|body` with newlines folded, reviews.log, env.log, unknown.log for unexpected calls) and a claude wrapper that answers `-p` itself and execs the fake harness for everything else.
