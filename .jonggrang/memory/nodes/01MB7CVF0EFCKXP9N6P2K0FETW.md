---
id: 01MB7CVF0EFCKXP9N6P2K0FETW
kind: convention
title: peer list's SCOPE/ONLINE text lives in peer::scope_text / peer::online_text; reuse, don't re-derive
about:
- crates/jg-cli/src/peer.rs
- crates/jg-cli/src/tui/peers.rs
links: []
supersedes: []
by:
  agent: a99
  task: peer-board-tab
  branch: master
created: 2027-01-01T01:11:59Z
---

The board's peers view and `peer list` both format rows from peer::rows with these helpers, so any scope/online wording change goes there once.
