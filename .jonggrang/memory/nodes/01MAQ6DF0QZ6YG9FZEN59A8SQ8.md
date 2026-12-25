---
id: 01MAQ6DF0QZ6YG9FZEN59A8SQ8
kind: gotcha
title: 'Secret-export rule: only literal values under secret names or secret-looking literals are denied'
about:
- crates/jg-hook/src/security.rs
links: []
supersedes: []
by:
  agent: a11
  task: script-scan-false-positive
  branch: master
created: 2026-12-25T18:11:38Z
---

security::exports_literal_secret strips expansions ($X, ${..}, $(..), backticks; closing delimiter may be missing because split_segments cuts quotes/parens) then denies if a literal remains and the name matches SECRET_NAME, or the literal matches looks_secret / a high-entropy word. Hooks run the INSTALLED binary: until jonggrang is reinstalled, heredocs containing `export X=...` text are still denied; use the Edit tool.
