---
id: 01MAN4NZYZY6ZJCJM2SXDQW49Z
kind: gotcha
title: 'attach --remote: a bare image path pasted without a trailing space goes to the clipboard bridge, not the drop upload'
about:
- docs/remote.md
- candi/src/remote/drop_upload.rs
- candi/src/client/clipboard_images.rs
- scripts/demo/**
links: []
supersedes: []
by:
  agent: a6
  task: anim-onboard-remote
  branch: master
created: 2026-12-24T23:02:51Z
---

A pasted '/x/shot.png' (no trailing space) lands in $TMPDIR/candi-clipboard-images-<uid>/. '/x/shot.png ' (with the trailing space terminals add) and other files go to $XDG_RUNTIME_DIR/jonggrang-drop-<uid>/. To fake a drop in tmux: load-buffer the path plus a trailing space, then paste-buffer -p.
