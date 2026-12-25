---
id: 01MAP24W41ZV4GGTC3EDRMZ9BH
kind: fact
title: 'Post-tool secret check does not redact output: sanitize_output only adds a warning with a redacted copy'
about:
- crates/jg-hook/src/security.rs
- crates/jg-hook/src/decide.rs
- docs/threat-model.md
links: []
supersedes: []
by:
  agent: a13
  task: threat-model-update
  branch: master
created: 2026-12-25T07:37:47Z
---

The agent already saw the raw tool output. Do not describe it as redaction in docs or reviews.
