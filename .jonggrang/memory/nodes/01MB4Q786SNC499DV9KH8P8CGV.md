---
id: 01MB4Q786SNC499DV9KH8P8CGV
kind: decision
title: OSC 7501 records live in TerminalState.program_records; the pane status is the most urgent record
about:
- candi/src/terminal/**
- candi/src/pane/osc.rs
- candi/src/pane/terminal.rs
- candi/src/app/actions.rs
links: []
supersedes: []
by:
  agent: a72
  task: candi-osc7501
  branch: master
created: 2026-12-31T00:15:27Z
---

terminal/program_status.rs parses 7501 into ProgramStatusUpdate (Set/Clear/PromptStart). The PTY inbox queues updates, AppEvent::ProgramStatusChanged{update} carries them, and TerminalState::apply_program_status_update_at applies them and calls set_program_status_at(records.summary()). Urgency: blocked > error > working > done > idle. Done/error map to AgentState::Idle (finished badge). After an exit or prompt the leftover done/error records hold no authority (program_records_live=false).
