---
id: 01MAN76K4QKKV7D48EA9Q0T8VA
kind: decision
title: 'attach --remote: every pasted/dropped file path goes through the drop upload; the image file-drop bridge is off there'
about:
- candi/src/client/clipboard_images.rs
- candi/src/client/mod.rs
- candi/src/remote/drop_upload.rs
- docs/remote.md
links: []
supersedes:
- 01MAN4NZYZY6ZJCJM2SXDQW49Z
by:
  agent: a12
  task: paste-bare-image-path
  branch: master
created: 2026-12-24T23:46:52Z
---

The stdin reader rewrites the drop to the server path before the client loop sees it. The loop's image file-drop bridge used to re-read that path (it exists locally when the server runs on this machine) and send it again into candi-clipboard-images. clipboard_images::file_drop_bridge_active(image_bridge_active, remote::drop_upload::drop_upload_active()) gates it now.
