---
id: 01MB8R6SW0CVNZ094WEPBAVA2F
kind: decision
title: 'machine install does not use candi''s remote seeding: own ssh + sh -c scripts, releases via update::fetch_verified'
about:
- crates/jg-cli/src/remote/**
- crates/jg-cli/src/update.rs
links: []
supersedes: []
by:
  agent: a114
  task: machine-install-remote
  branch: master
created: 2027-01-01T13:49:39Z
---

candi's install code in remote/attach.rs is private and refuses release downloads in embedded builds. remote/install.rs runs `ssh -T <target> sh -c '<script>' sh <args>`. Scripts must contain no ' or \ so they pass any login shell (fish too); a test asserts this. Fake hosts in tests: an ssh script that drops options and the target and runs the command with HOME=<tmp> and PATH=<fake uname dir>:/usr/bin:/bin. Keep the PATH that narrow, or the developer's real ~/.local/bin/jonggrang leaks into the probe.
