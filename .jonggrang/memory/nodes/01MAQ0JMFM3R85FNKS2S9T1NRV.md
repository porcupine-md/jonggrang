---
id: 01MAQ0JMFM3R85FNKS2S9T1NRV
kind: fact
title: The hook emits tool.failed {tool, sig} on PostToolUseFailure or a payload with a non-empty `error`
about:
- crates/jg-hook/src/decide.rs
- crates/jg-cli/src/watchdog.rs
links: []
supersedes: []
by:
  agent: a12
  task: agent-watchdog
  branch: master
created: 2026-12-25T16:29:36Z
---

decide.rs failed_call(): sig is the tool name plus its command, path or pattern, whitespace-collapsed and cut to 160 chars. The watchdog counts identical sigs in a row. Change the sig format and you change what counts as 'the same call'.
