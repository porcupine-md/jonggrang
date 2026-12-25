---
id: 01MAPCFBNTT1TCFG450RJ7BHQ7
kind: gotcha
title: 'candi binds two sockets: <stem>-client.sock is 7 bytes longer than candi.sock and hits macOS''s 104-byte limit first'
about:
- candi/src/server/**
- crates/jg-cli/src/runtime.rs
- crates/jg-cli/tests/**
links: []
supersedes: []
by:
  agent: a12
  task: macos-server-exits-on-create
  branch: master
created: 2026-12-25T10:38:17Z
---

HeadlessServer::new binds client_socket_path() = derive_client_socket_from_api_socket(api sock). On macOS a path that fits for candi.sock can still fail for candi-client.sock; /tmp also resolves to /private/tmp (+8). jg-cli runtime::check_socket_len checks both. The symptom was app.shutdown with no 'candi server started' line, and the client got 'receiving on a closed channel' because the API socket is already live before HeadlessServer::new.
