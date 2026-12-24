---
id: 01MAN7989TYKHBE5QW1SMZ4J7E
kind: convention
title: 'e2e under load: `e2e run --slow N` scales timeouts; a short TMPDIR moves the sandbox'
about:
- crates/jg-cli/tests/e2e_smoke.rs
- crates/jg-cli/src/e2e/**
- crates/jg-cli/src/e2e.rs
- e2e/**
links: []
supersedes: []
by:
  agent: a13
  task: e2e-smoke-flake
  branch: master
created: 2026-12-24T23:48:19Z
---

Sandboxes go to $TMPDIR/jg-e2e-<id> when TMPDIR is at most 40 chars (else /tmp). A test that checks for leftovers must look only at its own sandboxes (E2E_SANDBOX=<its tmp>/jg-e2e-*), never at all of /tmp: other agents run e2e at the same time. e2e_smoke uses a private TMPDIR plus --slow 4.
