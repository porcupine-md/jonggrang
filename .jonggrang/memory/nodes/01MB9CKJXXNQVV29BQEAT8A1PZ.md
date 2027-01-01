---
id: 01MB9CKJXXNQVV29BQEAT8A1PZ
kind: gotcha
title: Do not set TMPDIR inside the repo when running jg-mcp tests
about:
- crates/jg-mcp/src/tests_operator_files.rs
links: []
supersedes: []
by:
  agent: a116
  task: pane-write-whitespace
  branch: master
created: 2027-01-01T19:46:09Z
---

operator_git_status_log_and_branches expects its temp dir not to be in a git repo; with TMPDIR under target/ git finds the parent checkout and the test fails. If /tmp hits a quota, point TMPDIR outside the checkout (e.g. ~/.cache/...).
