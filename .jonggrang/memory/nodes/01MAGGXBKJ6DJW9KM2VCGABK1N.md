---
id: 01MAGGXBKJ6DJW9KM2VCGABK1N
kind: decision
title: The client resolves jonggrang project roots through jonggrang.root and never on its own filesystem
about:
- candi/src/client/shell/**
links: []
supersedes: []
by:
  agent: a6
  task: shell-remote-root
  branch: master
created: 2026-12-23T04:00:23Z
---

Client code must not check .jonggrang/ or current_exe() locally: with attach --remote they belong to the laptop. Use ClientShellState::server_roots(&self.jonggrang_servers, &self.active_endpoint_id) and pass Roots to pane_context/resolve_board/hidden_agents. To make a pane's directories known, push them to jonggrang_root_refresh (tick_jonggrang sends them). The server's exe for typed commands is jonggrang_servers[endpoint].exe; see board_command.
