---
id: 01MAMDQ7MZ435SR7SPM522GKAN
kind: convention
title: 'e2e remote paste checks: have the pane''s shell write the paste to a file and read it over ssh, not the screen'
about:
- e2e/2*
- docs/e2e.md
links: []
supersedes: []
by:
  agent: a11
  task: remote-paste-e2e
  branch: master
created: 2026-12-24T16:21:35Z
---

Type `printf '%s\n' `, then the bracketed paste, then ` > "$D/out"` and CR, as separate fifo writes 0.5s apart. A drop is recognised only when one stdin read holds just the paste, and the pane wraps long paths on screen. Fake the local clipboard with a fake xclip on PATH, DISPLAY set and WAYLAND_DISPLAY unset; no product seam is needed.
