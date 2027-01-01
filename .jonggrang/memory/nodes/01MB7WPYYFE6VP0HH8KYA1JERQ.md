---
id: 01MB7WPYYFE6VP0HH8KYA1JERQ
kind: module
title: jg_hook::transcript reads agent harness logs (claude, codex) into redacted events with a <offset>.<skip> cursor
about:
- crates/jg-hook/src/transcript*
- crates/jg-mcp/src/operator*.rs
links: []
supersedes: []
by:
  agent: a102
  task: transcript-core
  branch: master
created: 2027-01-01T05:49:08Z
---

locate(&AgentSession, &Homes::from_env()) → TranscriptFile; read(file, Some(&cursor), limit) → Page{events, cursor, more, reset}. Cursor.skip counts events already returned from the line at offset (one Claude line can hold several tool_use blocks). Only complete lines are parsed. Format in docs/transcript.md. The operator tool agent_transcript should just wrap these.
