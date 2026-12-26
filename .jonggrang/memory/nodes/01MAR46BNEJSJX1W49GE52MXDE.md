---
id: 01MAR46BNEJSJX1W49GE52MXDE
kind: gotcha
title: Headless chromium here lacks libasound.so.2; fetch the deb from archive.ubuntu.com and set LD_LIBRARY_PATH
about:
- .jonggrang/site/**
links: []
supersedes: []
by:
  agent: a22
  task: site-team-anim
  branch: master
created: 2026-12-26T02:52:02Z
---

Playwright's cached chromium-1260 / headless-shell fail with 'libasound.so.2: cannot open shared object'. apt-get download hits a dead mirror; curl -O http://archive.ubuntu.com/ubuntu/pool/main/a/alsa-lib/libasound2t64_<ver>_amd64.deb, dpkg-deb -x into the scratchpad, and run node with LD_LIBRARY_PATH=<x>/usr/lib/x86_64-linux-gnu. Pass executablePath to the cached browser; add --use-angle=swiftshader for WebGL.
