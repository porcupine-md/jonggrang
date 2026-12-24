---
id: 01MAEV1VKFNJ83TFFN5TAH13EW
kind: decision
title: Commit fields go through Ledger::finish_with; finish() stays for fakes
about:
- crates/jg-proto/src/lib.rs
- crates/jg-core/src/lib.rs
- crates/jg-mcp/**
- crates/jg-cli/src/task.rs
- crates/jg-hook/assets/pi-extension.ts
links: []
supersedes: []
by:
  agent: worker-1
  task: t1
  branch: master
created: 2026-12-22T12:19:08Z
---

jg_proto::CommitFields {context,what,why,tradeoff,caveats} is passed via the default trait method Ledger::finish_with (default ignores fields and calls finish), so fakes in jg-hook/jg-mcp didn't need changes. SqliteLedger overrides it; task_commit_message_with renders non-blank fields after the goal in CommitFields::LABELS order, wrapped at 72 with 2-space continuation. MCP `commit` object, CLI --context/--what/--why/--tradeoff/--caveats, pi jg_task_done commit{} all map to it.
