---
id: 01MAME8ZG8TEKBT9K1BS6EBZMD
kind: convention
title: 'Client termination signals: use client::termination, not ctrlc, on unix; exit 128+signal after restore'
about:
- candi/src/client/**
links: []
supersedes: []
by:
  agent: a11
  task: attach-sigterm-restore
  branch: master
created: 2026-12-24T16:31:16Z
---

client/termination.rs registers SIGINT/SIGTERM/SIGHUP with signal-hook, records the first signal and sets should_quit. run_client exits with 128+signal after terminal_guard.restore(). ctrlc stays for Windows only. Its unit test uses SIGUSR2, because catching INT/TERM in the test process would swallow a Ctrl-C of the test run.
