---
id: 01MB61FJ5GD79SBC43Z61XJDXQ
kind: module
title: 'Tunnel pane stream: daemon::serve_pane runs `mcp --operator --pane-stream ID`; reuse it for lite'
about:
- crates/jg-tunnel/src/daemon.rs
- crates/jg-tunnel/src/lite.rs
- crates/jg-tunnel/src/lite/**
- crates/jg-mcp/src/operator_pane_stream.rs
links: []
supersedes: []
by:
  agent: a91
  task: t23
  branch: master
created: 2026-12-31T12:34:00Z
---

serve_pane(d, dev, req, r, w) is transport-generic: it validates the id, spawns the operator child (pane_args = operator_args + --pane-stream/--pane-scrollback), copies child stdout (frames) to w and kills the child when r hits EOF. The child (jg-mcp operator_pane_stream.rs) does the scope check and the candi socket; refusals are TAG_ERROR frames. Lite (t24) only needs to route StreamKind::Pane to serve_pane after reading the PaneRequest line.
