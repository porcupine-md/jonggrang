---
id: 01MAMDQ7MX9TG36T4BBMYW7AE3
kind: fact
title: 'remote-drop / remote-image-paste e2e: observed results (all pass, no product bug)'
about:
- e2e/21-*
- e2e/22-*
- candi/src/remote/drop_upload.rs
- candi/src/server/clipboard_image.rs
links: []
supersedes: []
by:
  agent: a11
  task: remote-paste-e2e
  branch: master
created: 2026-12-24T16:21:35Z
---

Observed 2026-12-24 against l4: a drop of 2 files (escaped name with space and both quotes, plus a PNG) gives 2 server paths in $XDG_RUNTIME_DIR/jonggrang-drop-<uid> with the same sha256, files 600 in a 700 dir. A single-quoted single PNG is drop-uploaded too, not staged as a clipboard image: the drop rewrite runs first, on the stdin reader thread. A missing path, plain text and a 51 MiB file reach the pane unchanged. Ctrl+V and an empty bracketed paste both stage the clipboard PNG in $TMPDIR/candi-clipboard-images-<uid> (same bytes, 600/700) and paste the path. A file older than 24h is removed at the next stage; staged files are removed within 0.2s of client disconnect.
