---
id: 01MATN1C0SZPBKCDCJ0SPR7PXH
kind: decision
title: 'Local MCP confirm protocol: handshake carries "confirm"; bridge replies one answer line'
about:
- crates/jg-cli/src/localmcp/**
- crates/jg-hook/src/localmcp.rs
links: []
supersedes: []
by:
  agent: a43
  task: local-mcp-guard
  branch: master
created: 2026-12-27T02:24:53Z
---

The hook (jg-hook localmcp::SocketConfirmer) dials <reg dir>/s and sends {token,name,confirm:{agent,server,tool,args,task}}. wire::check_hello returns Handshake::Confirm(req) (reply() gives None for it). The bridge must ask the user, write wire::confirm_reply(Answer::Once|Task|Deny) ({"ok":true,"answer":...}) and close. The hook times out after CONFIRM_SECS=60 and treats that as deny. 'Task' grants are lines in <reg dir>/grants, so they reset on detach.
