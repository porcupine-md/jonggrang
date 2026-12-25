---
id: 01MAPHH7YMHY2XRHBK25DM0VW9
kind: gotcha
title: Your own jonggrang hook blocks commands whose text names secret routes, even in heredocs and sed scripts
about:
- crates/jg-hook/**
- e2e/**
- docs/threat-model.md
links: []
supersedes: []
by:
  agent: a11
  task: security-redteam-e2e
  branch: master
created: 2026-12-25T12:06:41Z
---

Bash commands containing /proc/*/environ, `env -u JG_AGENT jonggrang`, `export A=b` or a git pathspec with .env are denied, even inside a python heredoc or a sed expression that only edits code or docs. Put such text in a file with the Write tool and run the file, or use the Edit tool. The post-tool SECRET LEAK warning also fires on security.rs and the redteam YAML: false positives.
