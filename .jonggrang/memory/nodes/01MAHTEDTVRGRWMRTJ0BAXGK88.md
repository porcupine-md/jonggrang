---
id: 01MAHTEDTVRGRWMRTJ0BAXGK88
kind: gotcha
title: Remote attach installs jonggrang into ~/.local/bin on the host unless one is on the remote PATH
about:
- crates/jg-cli/src/e2e/fake.rs
- e2e/13-remote-attach.yaml
- candi/src/remote/attach.rs
links: []
supersedes: []
by:
  agent: a11
  task: e2e-runner
  branch: master
created: 2026-12-23T16:06:14Z
---

candi remote attach discovers the remote binary via `command -v jonggrang`, then ~/.local/bin, ~/.cargo/bin, /usr/local/bin, and otherwise installs to ~/.local/bin. The e2e sandbox avoids that with its own `ssh` wrapper (`e2e ssh-wrap`). The wrapper prefixes every remote command with $E2E_REMOTE_PREFIX, which puts ~/.cache/jg-e2e/<id>/bin first on PATH and points the XDG config/state/runtime dirs there. candi passes ssh options AFTER the destination (`ssh … host -n cmd`), so a wrapper must skip options on both sides of the host. On l4 another project runs (~/sid-runs): touch only the temp dir, and pkill only by its exact path.
