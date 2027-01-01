---
id: 01MB8SQMF4KC74CP8C2Y29WYBX
kind: convention
title: 'Operator errors: branch on data.code (stable enum HOST_ERROR_CODES), mapped by host_code() in operator.rs'
about:
- crates/jg-mcp/src/operator*.rs
- crates/jonggrang-sdk/src/error.rs
- sdk/ts/src/errors.ts
- sdk/python/src/jonggrang_sdk/errors.py
links: []
supersedes: []
by:
  agent: a102
  task: op-error-codes-ping
  branch: master
created: 2027-01-01T14:16:19Z
---

Every operator JSON-RPC error and isError tool result gets data.code from host_code(text)/rpc_host_code. A new refusal message or fine error code must map into HOST_ERROR_CODES; test host_codes_cover_every_code_class asserts every ERROR_CODES entry maps to a stable code.
