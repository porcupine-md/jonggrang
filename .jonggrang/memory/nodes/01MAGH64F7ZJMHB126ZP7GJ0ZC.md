---
id: 01MAGH64F7ZJMHB126ZP7GJ0ZC
kind: gotcha
title: Claude Code sends a failed tool call (Bash non-zero exit) as PostToolUseFailure, not PostToolUse
about:
- crates/jg-hook/**
links: []
supersedes: []
by:
  agent: a11
  task: done-commits-lease-changes
  branch: master
created: 2026-12-23T04:05:11Z
---

A hook wired only to PostToolUse never sees a command that exits non-zero. That is how a python script's write to state.rs (it asserted on a later file) went unattributed and left out of shell-remote-root's commit. jonggrang now wires both events to post_tool. The failure payload has `error` instead of `tool_response`, and the answer's hookEventName must be PostToolUseFailure (harness::retarget).
