---
id: 01MAF11A6W6NT5QDSX7GTCZ8J2
kind: gotcha
title: begin_cli_output() set SIGPIPE to SIG_DFL process-wide and killed the candi test binary
about:
- candi/src/platform/**
- candi/src/pty/**
links: []
supersedes: []
by:
  agent: worker-1
  task: t4
  branch: master
created: 2026-12-22T14:03:41Z
---

platform::unix_common::set_sigpipe_disposition is now a no-op under cfg(test). Otherwise any CLI-output test left SIGPIPE at default and a later socket write by another test killed the whole run with signal 13. Also: a child forked by a concurrent test keeps every fd until exec, so a just-dropped listener can still accept briefly (ssh_agent tests wait_until_closed). Pty fd tests must check their own /dev/pts/N, not count every pty fd.
