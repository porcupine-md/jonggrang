---
id: 01MAGJV5FAFHEH1PVKHYMP333X
kind: convention
title: 'Drop-upload toasts: reader sends DropUploadEvent on the client loop queue; shell owns the 1 s progress delay'
about:
- candi/src/remote/drop_upload.rs
- candi/src/client/shell/drop_upload.rs
- candi/src/client/input.rs
- candi/src/client/mod.rs
links: []
supersedes: []
by:
  agent: a11
  task: drop-upload-toast
  branch: master
created: 2026-12-23T04:34:09Z
---

remote::drop_upload::upload_drop(data, uploader, notify) is the testable entry (fake DropUploader). Started is sent only once uploading begins (oversized drops send only Failed). client/shell/drop_upload.rs turns events into visible_endpoint_notice with key code "drop_upload"; Finished clears only that notice. tick_drop_upload runs in the Timer arm of client/mod.rs.
