---
id: 01MB8H58TJVCEZ5491JZYYQNVS
kind: decision
title: Agent model = live model (transcript/payload) over launch model; budget via jg_hook effective_model
about:
- crates/jg-hook/src/identity.rs
- crates/jg-mcp/src/operator_tools.rs
- crates/jg-cli/src/board.rs
links: []
supersedes: []
by:
  agent: a108
  task: live-model-permission-mode
  branch: master
created: 2027-01-01T11:46:29Z
---

ContextState.live_model is the newest main-thread assistant message.model in the Claude transcript (or the payload's model / model.id). effective_model(launch, live) keeps the launch id only while both are the same family (opus/sonnet/haiku/fable) and the live id has no window suffix, so opus[1m] keeps 1M when the transcript says claude-opus-5-5. budget_with passes launch.or(state.model) to it.
