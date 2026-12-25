---
id: 01MAPJG3P4HMEMMQ4FC91FSNYX
kind: fact
title: 'jonggrang.dev deploys via the ''Workers Builds: jonggrang'' check; docs live at /docs/<page>'
about:
- docs/**
- README.md
links: []
supersedes: []
by:
  agent: a12
  task: security-docs-web
  branch: master
created: 2026-12-25T12:23:33Z
---

After a push to porcupine-md/jonggrang.dev main, poll `gh api repos/porcupine-md/jonggrang.dev/commits/<sha>/check-runs` for 'Workers Builds: jonggrang' success (under a minute). /docs/<page>.html redirects 307 to /docs/<page>. A new docs page needs an entry in tools/build-docs.py USING/DEVELOPING.
