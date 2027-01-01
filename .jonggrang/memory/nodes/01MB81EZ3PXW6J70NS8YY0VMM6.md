---
id: 01MB81EZ3PXW6J70NS8YY0VMM6
kind: gotcha
title: clean's fake cargo must be exec'd by name, not via /bin/sh <file>
about:
- crates/jg-cli/src/clean.rs
links: []
supersedes: []
by:
  agent: a106
  task: flaky-etxtbsy-tests
  branch: master
created: 2027-01-01T07:12:09Z
---

builds_from_proc matches /proc/<pid>/comm against BUILD_NAMES, and a script's comm is its file name, so `sh bin/cargo` would show as `sh` and the build would not be seen. Use write_executable to avoid ETXTBSY instead.
