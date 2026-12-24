---
id: 01MAKVMPPPF4247WJBB3W60PT8
kind: gotcha
title: '`tty </dev/tty` prints /dev/tty, not the real device: use `tty 0<&1` or `ps -o tty= -p $$`'
about:
- install.sh
- scripts/test-install.sh
links: []
supersedes: []
by:
  agent: a11
  task: macos-onboard-tty-2
  branch: master
created: 2026-12-24T11:05:37Z
---

ttyname() on the /dev/tty alias returns the alias itself. install.sh finds the real device (/dev/pts/N, /dev/ttysNNN) through stdout (already required to be a terminal), then ps. macOS kqueue cannot poll /dev/tty.
