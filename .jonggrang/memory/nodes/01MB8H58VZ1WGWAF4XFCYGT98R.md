---
id: 01MB8H58VZ1WGWAF4XFCYGT98R
kind: gotcha
title: 'Claude transcript read is incremental: ContextState.transcript + offset cursor'
about:
- crates/jg-hook/src/identity.rs
links: []
supersedes: []
by:
  agent: a108
  task: live-model-permission-mode
  branch: master
created: 2027-01-01T11:46:29Z
---

read_transcript reads only bytes after offset when the same path was read before and fewer than 512 KiB were appended; otherwise it reads the tail. offset is the end of the last complete line (a half-written line is not consumed). Tests that build ContextState literals need ..Default::default().
