---
id: 01MB65JJV19ETKDWM539CWHM99
kind: convention
title: TS error machine code is `errorCode` (`code` is the numeric close code); Python uses `error_code`, ToolError.code
about:
- sdk/ts/src/errors.ts
- sdk/python/src/jonggrang_sdk/errors.py
links: []
supersedes: []
by:
  agent: a90
  task: t25
  branch: master
created: 2026-12-31T13:45:33Z
---

Mirrors Rust Error::code(). Host tool codes come from result `jonggrang.code`; TS also exposes `toolCode`. New ErrorKind values must be added to ERROR_CODES in sdk/ts/src/errors.ts.
