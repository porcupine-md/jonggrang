---
id: 01MAQ0CQK10K2NG0QS75CNWRMJ
kind: fact
title: 'e2e: stub an OS command by writing it into $E2E_SANDBOX/bin before `up`'
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a14
  task: notify-events
  branch: master
created: 2026-12-25T16:26:22Z
---

That bin dir is first on PATH for the candi server and the board it starts. Hard-code the log path when writing the stub (unquoted heredoc), since panes may not get E2E_RECORDS. See e2e/30-notify.yaml.
