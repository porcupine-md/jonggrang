---
id: 01MB7WX8TJESJMM6ADFJBCT4WD
kind: gotcha
title: Claude Notification payload has no answer keys; idle_prompt also fires ~60s after a normal Stop
about:
- crates/jg-hook/src/harness/state.rs
- crates/jg-hook/src/harness/claude.rs
- crates/jg-core/src/agentstate.rs
links: []
supersedes: []
by:
  agent: a101
  task: agent-state-core
  branch: master
created: 2027-01-01T05:52:35Z
---

permission_prompt gets fixed keys 1/2/3 (Claude's numbered menu: Yes / Yes don't ask again / No). Reliable while Claude keeps that menu; refine from pane text with screen_answer_keys. idle_prompt is only treated as needs_input when the state is still working (turn interrupted, no Stop). Codex has no approval/notification hook at all (notify = agent-turn-complete only).
