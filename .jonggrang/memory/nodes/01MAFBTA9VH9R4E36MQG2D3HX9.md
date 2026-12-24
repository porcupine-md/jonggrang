---
id: 01MAFBTA9VH9R4E36MQG2D3HX9
kind: decision
title: Multi-file Codex apply_patch is normalized as a synthetic Bash command naming every path
about:
- crates/jg-hook/src/harness/codex.rs
- crates/jg-hook/src/decide.rs
- crates/jg-proto/src/lib.rs
links: []
supersedes: []
by:
  agent: a7
  task: codex-adapter
  branch: master
created: 2026-12-22T17:12:06Z
---

HookInput has one file_path. A one-file patch becomes Edit (or Write for Add) with that path, so it gets the pre-edit lease guard. Several files become Tool::Bash with `apply_patch -- <quoted paths>`, so the bash guard snapshots git status and blocks afterwards. If HookInput ever gets several paths, switch codex normalize to them for a pre-edit deny.
