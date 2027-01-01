---
id: 01MB8SAX6KXC76DP4Y305VKBHQ
kind: convention
title: 'Operator errors: data.code is the stable code, from host_code(text) / op_error_reply; add new codes everywhere'
about:
- crates/jg-mcp/src/operator*.rs
- crates/jonggrang-sdk/src/error.rs
- sdk/ts/src/errors.ts
- sdk/python/src/jonggrang_sdk/errors.py
links: []
supersedes: []
by:
  agent: a108
  task: op-error-codes-ping
  branch: master
created: 2027-01-01T14:09:22Z
---

Tool error results get result.data.code = host_code(text) (maps the finer error_code + a conflict override); JSON-RPC errors must go through op_error_reply (adds error.data.code). A new code needs HOST_ERROR_CODES + the SDK HOST_CODES lists (Rust error.rs, TS errors.ts, Python errors.py) which unit tests compare to spec operator.error_codes.enum. New refusal texts must classify right: add them to host_codes_cover_every_code_class.
