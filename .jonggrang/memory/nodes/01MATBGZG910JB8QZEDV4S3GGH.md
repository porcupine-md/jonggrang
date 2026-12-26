---
id: 01MATBGZG910JB8QZEDV4S3GGH
kind: fact
title: The picker's remote_client flag comes from CANDI_REMOTE_PREFERENCES_IDENTITY only
about:
- e2e/**
- candi/src/client/session_switch.rs
links: []
supersedes: []
by:
  agent: a40
  task: picker-real-e2e
  branch: master
created: 2026-12-26T23:38:39Z
---

session_switch::remote_client() checks CANDI_REMOTE_PREFERENCES_IDENTITY (JSON [target, session]); handshake's is_remote_client_process() checks CANDI_REMOTE_KEYBINDINGS instead. e2e simulates an attach --remote picker by setting only the first on a local `jonggrang attach`.
