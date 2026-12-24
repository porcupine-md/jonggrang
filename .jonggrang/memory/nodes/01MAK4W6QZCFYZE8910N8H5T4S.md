---
id: 01MAK4W6QZCFYZE8910N8H5T4S
kind: decision
title: Remote version checks use jonggrang's release (candi::host_version), not candi's version
about:
- candi/src/remote/**
- candi/src/lib.rs
- candi/src/cli/status.rs
- crates/jg-cli/src/runtime.rs
links: []
supersedes: []
by:
  agent: a11
  task: remote-version-warning-2
  branch: master
created: 2026-12-24T04:27:46Z
---

candi's own version is identical on both sides of an embedded jonggrang, so compare host_version: jonggrang calls candi::set_host_version(CARGO_PKG_VERSION) in runtime::run_candi, and `status client --json` reports it as host_version (absent = an old remote, so 'could not check'). The pure logic is candi/src/remote/version_check.rs; JONGGRANG_NO_VERSION_WARNING=1 silences it.
