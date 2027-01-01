---
id: 01MB7WPYYG9VA3KRC7WZVHS7J6
kind: gotcha
title: 'Claude sessions are recorded as id+root, not a path: the transcript path is rebuilt from the root'
about:
- crates/jg-hook/src/transcript*
- crates/jg-hook/src/resume.rs
links: []
supersedes: []
by:
  agent: a102
  task: transcript-core
  branch: master
created: 2027-01-01T05:49:08Z
---

AgentSession for claude has kind=id; the log is <CLAUDE_CONFIG_DIR or ~/.claude>/projects/<root with non-[A-Za-z0-9] as '-'>/<id>.jsonl (transcript::claude_project_dir). If Claude Code changes that encoding, locate() returns NotFound.
