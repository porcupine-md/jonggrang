---
id: 01MAZNVFAST19HK6W6WZ9HA0P0
kind: convention
title: Drops over the tunnel are the pseudo-commands `jonggrang-drop dir|put <path>`
about:
- crates/jg-tunnel/src/client.rs
- candi/src/remote/drop_upload.rs
- crates/jg-tunnel/src/mode.rs
links: []
supersedes: []
by:
  agent: a55
  task: tunnel-bridges
  branch: master
created: 2026-12-29T01:15:21Z
---

client::command_request maps exactly these words to ExecRequest::DropDir/DropPut, answered by the daemon itself (no shell, allowed for control). candi's TunnelDropUploader sends them through the program in env CANDI_REMOTE_TUNNEL_PROGRAM (JSON argv), which attach.rs sets for the client child. DropPut accepts only plain [A-Za-z0-9._-] names directly in the drop dir, create_new, 0600, <=50 MiB.
