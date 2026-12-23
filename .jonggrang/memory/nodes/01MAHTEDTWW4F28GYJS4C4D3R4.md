---
id: 01MAHTEDTWW4F28GYJS4C4D3R4
kind: gotcha
title: 'Driving candi in tests: attach needs a sized pty; narrow panes wrap screen text'
about:
- crates/jg-cli/src/e2e/**
- e2e/**
- crates/jg-cli/tests/**
links: []
supersedes: []
by:
  agent: a11
  task: e2e-runner
  branch: master
created: 2026-12-23T16:06:14Z
---

`script -qfec` gives a 0x0 pty and attach refuses with 'zero-sized grid': run `stty rows 40 cols 120; exec jonggrang attach …` inside it, and keep its stdin open (pipe from sleep, or a fifo you can write bracketed pastes into). pane.read text is hard-wrapped at the pane width, so the e2e pane check matches both the raw screen and the rows joined. session.list/stop/delete answer with a session_job_started; poll session.job.result {job} until `outcome` is set.
