---
id: 01MB8CJYCTF1Z9334DYVJQX91Y
kind: decision
title: 'opencode has no transcript reader: its sessions live in a fast-changing SQLite schema'
about:
- crates/jg-hook/src/transcript*
- docs/transcript.md
links: []
supersedes: []
by:
  agent: a102
  task: transcript-pi-opencode
  branch: master
created: 2027-01-01T10:26:34Z
---

opencode (1.19.x) keeps sessions in ~/.local/share/opencode/opencode.db: v1 message/part tables and v2 event-sourced session_message/session_part, with about 80 migrations in a year, one of them a reset. jg-hook has no rusqlite. agent_transcript returns supported:false for opencode; the session id is still recorded (resume::session_ref), so a reader can come later. Rationale in docs/transcript.md#why-not-opencode.
