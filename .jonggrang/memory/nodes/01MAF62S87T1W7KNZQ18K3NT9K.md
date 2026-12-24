---
id: 01MAF62S87T1W7KNZQ18K3NT9K
kind: decision
title: Board-side team changes go through the jonggrang CLI as a child process, never agentcmd in-process
about:
- crates/jg-cli/src/autoscale.rs
- crates/jg-cli/src/agentcmd.rs
- crates/jg-mcp/src/lib.rs
links: []
supersedes: []
by:
  agent: a5
  task: autoscale
  branch: master
created: 2026-12-22T15:31:52Z
---

autoscale's Cli actor runs `jonggrang --root <p.root> --json agent add --harness H` / `agent stop <id>` via Command::output(), like jg_mcp's run_jonggrang (agent_add/agent_stop tools). Reason: agentcmd::add/stop println!/print_json to stdout, which corrupts the board TUI during Engine::tick (the TUI only term.clear()s after user-initiated team actions). Binary = $JONGGRANG_BIN, else current_exe(). Reuse this when code inside the board/watch needs the add/stop path; do not call agentcmd::add in-process from a round.
