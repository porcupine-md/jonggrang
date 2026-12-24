---
id: 01MAGGA7XF1VX5GB1K1C4ZPE8T
kind: gotcha
title: 'A remote attach client must never prompt for SSH: use RemoteSsh::for_drop_upload (BatchMode) for client-side ssh'
about:
- candi/src/remote/attach.rs
- candi/src/remote/drop_upload.rs
links: []
supersedes: []
by:
  agent: a11
  task: remote-drop-upload
  branch: master
created: 2026-12-23T03:49:57Z
---

The candi client owns the terminal in raw mode, so an ssh password or host-key prompt would hang or garble the screen. for_drop_upload builds RemoteSsh with the attach's managed options (control master reuse) and noninteractive=true. Its drop_dir_output and upload_file take an Instant deadline instead of the fixed 15 s timeout.
