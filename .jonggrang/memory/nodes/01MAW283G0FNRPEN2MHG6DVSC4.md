---
id: 01MAW283G0FNRPEN2MHG6DVSC4
kind: gotcha
title: 'CLI tests must not read $JG_AGENT: agents run tests with it set'
about:
- crates/jg-cli/src/**
links: []
supersedes: []
by:
  agent: a48
  task: review-cli-2
  branch: master
created: 2026-12-27T15:35:00Z
---

reviewflow::cli::run_with takes env_agent explicitly; run() passes project::agent_opt(None). A test reading the env saw the running agent's id (e.g. a48) and failed with 'no agent'. Same pattern for any CLI command that resolves the acting agent.
