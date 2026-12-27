---
id: 01MATQCDF7815YRZ6QZSM8VGQY
kind: convention
title: 'Confirm client protocol: JG_LOCAL_MCP_CONFIRM socket + token, newline JSON ask/gone/answer'
about:
- crates/jg-cli/src/localmcp/confirm.rs
- candi/src/client/shell/**
- candi/src/remote/attach.rs
- crates/jg-cli/src/remote.rs
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-confirm-2
  branch: master
created: 2026-12-27T03:05:52Z
---

Client sends {token}; broker sends {op:ask,id,server,tool,agent,task,args,secs} (all pending on connect) and {op:gone,id}; client answers {op:answer,id,answer:once|tool10m|detach|deny}. Env reaches the local client child via candi::set_remote_client_env (candi/src/remote/attach.rs REMOTE_CLIENT_ENV), set in jg-cli remote::attach before run_candi.
