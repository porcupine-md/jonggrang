---
id: 01MAPHYA67CCKYHZAFGAGD8QAJ
kind: gotcha
title: Test helpers that pipe stdin to a short-lived child must ignore EPIPE
about:
- crates/jg-cli/src/e2e/**
- crates/**/tests/**
links: []
supersedes: []
by:
  agent: a11
  task: security-redteam-e2e
  branch: master
created: 2026-12-25T12:13:50Z
---

redteam.rs run_hook wrote the payload to `sh -c true` / `exit 2`. The child could exit first, and write_all returned Broken pipe, which flaked only in the full cargo test run. Ignore the write error and judge by exit code and output. Also give each test its own tempfile::tempdir(), not std::env::temp_dir().
