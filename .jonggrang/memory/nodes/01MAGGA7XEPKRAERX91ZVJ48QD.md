---
id: 01MAGGA7XEPKRAERX91ZVJ48QD
kind: decision
title: 'Remote attach file drops: upload in the stdin reader thread (remote/drop_upload.rs), not in the client loop'
about:
- candi/src/remote/drop_upload.rs
- candi/src/client/input.rs
links: []
supersedes: []
by:
  agent: a11
  task: remote-drop-upload
  branch: master
created: 2026-12-23T03:49:57Z
---

client/input.rs send_unix_input_chunks calls remote::drop_upload::rewrite_remote_drop on each framed chunk. It returns early unless the chunk starts with ESC[200~ and CANDI_REMOTE_PREFERENCES_IDENTITY is set (remote attach client). The upload blocks the reader, so later input stays in order behind the rewritten paste. Any failure forwards the original bytes and logs a warning.
