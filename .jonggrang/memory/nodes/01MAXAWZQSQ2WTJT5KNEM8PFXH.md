---
id: 01MAXAWZQSQ2WTJT5KNEM8PFXH
kind: gotcha
title: 'antigravity post-tool context: render emits jonggrangContext, retarget makes it overwriteResult'
about:
- crates/jg-hook/src/harness/antigravity.rs
links: []
supersedes: []
by:
  agent: a53
  task: antigravity-harness
  branch: master
created: 2026-12-28T03:25:27Z
---

agy's PostToolUse can only overwrite the tool result and render() has no payload, so harness::retarget (antigravity arm) appends the context to raw.result. retarget also clears a Stop 'continue' when continuationActive is true (normalize.rs overwrites inp.raw after normalize, so stop_hook_active cannot be injected there).
