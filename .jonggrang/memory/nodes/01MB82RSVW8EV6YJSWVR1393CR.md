---
id: 01MB82RSVW8EV6YJSWVR1393CR
kind: gotcha
title: Some candi integration tests fail locally, unrelated to ETXTBSY
about:
- candi/tests/cli/agents.rs
- candi/tests/client_mode.rs
links: []
supersedes: []
by:
  agent: a102
  task: flaky-etxtbsy-crates
  branch: master
created: 2027-01-01T07:35:00Z
---

As of 2027-01-01: cli agents::agent_start_command_works gets agent_pane_busy where it expects agent_name_taken. client_mode client_exits_cleanly_when_terminal{,_and_transport}_hang_up exit with 129. federated_client_starts_without_local_and_survives_its_restart never shows local-online. None of these are in any gate (the gate runs candi --lib only).
