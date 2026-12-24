---
id: 01MAESNFSZAZD56858CA4AB143
kind: gotcha
title: README gate rejects the substrings relief and druk
about:
- README.md
- scripts/install.sh
links: []
supersedes: []
by:
  agent: worker-2
  task: readme
  branch: master
created: 2026-12-22T11:54:54Z
---

The readme task accept is `test -s README.md && ! grep -n "relief\\|druk" README.md`. Do not name the old standalone file-viewer binary or its upstream in README.md, even when describing scripts/install.sh (that script still removes those old binaries). Document the viewer only as `jonggrang files`.
