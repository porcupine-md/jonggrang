---
id: 01MAW38RDJRAXZ5WMDKNTZ7ZG9
kind: gotcha
title: 'Claude transcript: compact_boundary and new sessions must reset context use'
about:
- crates/jg-hook/src/identity.rs
- crates/jg-core/src/**
links: []
supersedes: []
by:
  agent: a48
  task: context-window
  branch: master
created: 2026-12-27T15:52:50Z
---

ledger heartbeat COALESCEs a None context_used, so a reader returning None keeps the old session's value forever. claude_transcript_tokens returns compactMetadata.postTokens on a compact_boundary newer than the last assistant usage, and 0 for a transcript read whole with no usage. Skip isSidechain and model <synthetic> entries.
