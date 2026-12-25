---
id: 01MAQ24MCRKAYAMASV2QVDHTM2
kind: convention
title: 'Fake glab: fixtures/glab.sh answers `glab api PATH` from api/<PATH with /?&=: as _>.json|.txt'
about:
- crates/jg-cli/src/forge/**
- crates/jg-cli/tests/forge_gitlab.rs
links: []
supersedes: []
by:
  agent: a11
  task: forge-gitlab
  branch: master
created: 2026-12-25T16:56:54Z
---

It logs every call to calls.log next to the script (or in $FAKE_GLAB_DIR). `auth status` fails when a logged-out file exists. Both the unit tests (forge/tests.rs) and tests/forge_gitlab.rs copy it into a temp dir and write the answers there.
