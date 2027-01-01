---
id: 01MB8MT5TFH7JM5KBFTXHDDEQK
kind: decision
title: 'Operator-owned panes: pane_open_shell records owner in <session dir>/operator-confirm/owned-panes.json'
about:
- crates/jg-mcp/src/operator_tty.rs
- crates/jg-mcp/src/operator_candi.rs
links: []
supersedes: []
by:
  agent: a102
  task: op-interactive-tty-5
  branch: master
created: 2027-01-01T12:50:20Z
---

Rows {session, pane, terminal, owner}; owner = device:<name> over the tunnel, else conn:<conn_tag>. terminal_id guards pane-id reuse. operator_tty::confirm_input is the single confirm rule for pane_send/keys/write/close: owned shell -> no confirm, else candi_confirm. pane_resize works only on owned panes (RESIZE_SHARED refusal). Tests override the file with operator_tty::set_owned_file.
