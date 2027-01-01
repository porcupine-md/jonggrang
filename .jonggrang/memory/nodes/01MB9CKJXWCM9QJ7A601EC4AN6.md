---
id: 01MB9CKJXWCM9QJ7A601EC4AN6
kind: convention
title: Terminal-input args use req_raw_str, not req_str (req_str trims and rejects whitespace-only)
about:
- crates/jg-mcp/src/**
links: []
supersedes: []
by:
  agent: a116
  task: pane-write-whitespace
  branch: master
created: 2027-01-01T19:46:09Z
---

lib.rs req_str rejects strings whose trim() is empty: fine for ids/names, wrong for raw terminal input like "\r" or " ". Use crate::req_raw_str (refuses only missing/empty, never trims) for data/text carried byte-exact to a pty, as pane_write does.
