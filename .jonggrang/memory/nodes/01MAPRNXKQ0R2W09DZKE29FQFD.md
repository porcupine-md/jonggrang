---
id: 01MAPRNXKQ0R2W09DZKE29FQFD
kind: gotcha
title: 'Headless screenshots of jonggrang.dev: playwright chromium needs libasound.so.2, which is missing here'
about:
- README.md
- docs/**
links: []
supersedes: []
by:
  agent: a11
  task: website-taglines
  branch: master
created: 2026-12-25T14:11:35Z
---

Download libasound2t64 .deb from archive.ubuntu.com (apt mirror unreachable), dpkg-deb -x into scratch, set LD_LIBRARY_PATH, run ~/.cache/ms-playwright/chromium_headless_shell-*/chrome-headless-shell --screenshot --window-size=1366,680. The fixed status bar covers the bottom ~30px. A commit in the site clone also needs Context/What/Why/Tradeoff/Caveats lines (commit hook).
