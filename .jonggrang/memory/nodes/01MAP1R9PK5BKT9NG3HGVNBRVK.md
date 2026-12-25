---
id: 01MAP1R9PK5BKT9NG3HGVNBRVK
kind: decision
title: OSC 52 clipboard policy is enforced in the client at ServerMessage::Clipboard (client/mod.rs)
about:
- candi/src/client/**
- candi/src/config/**
links: []
supersedes: []
by:
  agent: a6
  task: remote-security
  branch: master
created: 2026-12-25T07:30:55Z
---

ServerMessage::Clipboard comes only from pane OSC 52. User copies take ClientShellAction::ClipboardWrite and are never gated. Policy: CANDI_CLIPBOARD_POLICY (from jonggrang attach --clipboard), else [clipboard] remote/local. Remote means an SSH endpoint or CANDI_REMOTE_PREFERENCES_IDENTITY set. The ask prompt is a ConfirmClose overlay with clipboard_write: Some(..). Only y or a click accepts it.
