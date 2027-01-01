---
id: 01MB8H58VYXMHHGAVZ2HRDDQ2Q
kind: fact
title: agent_state row holds live_model and permission_mode; record_agent_runtime pushes agent.state on change
about:
- crates/jg-core/src/agentstate.rs
- crates/jg-cli/src/hook.rs
links: []
supersedes: []
by:
  agent: a108
  task: live-model-permission-mode
  branch: master
created: 2027-01-01T11:46:29Z
---

jonggrang hook (crates/jg-cli/src/hook.rs record_runtime) runs after jg_hook::run: it loads ContextState(root, id).live_model and harness::state::permission_mode(payload), then calls ledger.record_agent_runtime (None keeps the stored value). Every agent.state event (tx_put, record_last_tool, runtime) now carries model, launch_model and permission_mode via with_model_fields.
