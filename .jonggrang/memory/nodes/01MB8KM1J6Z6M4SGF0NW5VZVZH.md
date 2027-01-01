---
id: 01MB8KM1J6Z6M4SGF0NW5VZVZH
kind: decision
title: Tool hooks with a tool_use_id are Signal::Tool; agent_call decides if they answer a permission prompt
about:
- crates/jg-core/src/agentstate.rs
- crates/jg-hook/src/harness/state.rs
links: []
supersedes: []
by:
  agent: a102
  task: needs-input-stacked-prompts-2
  branch: master
created: 2027-01-01T12:29:30Z
---

record_tool_call: while a permission prompt waits on tracked calls (agent_call.prompt=1), another call's PreToolUse stacks (pending+1), a waited-on call's PostToolUse removes one, unrelated PostToolUse changes nothing. Prompt submit/Stop/SessionStart forget all calls. Tool hooks without an id are still Signal::Working (old rule).
