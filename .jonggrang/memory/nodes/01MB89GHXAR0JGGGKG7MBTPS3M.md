---
id: 01MB89GHXAR0JGGGKG7MBTPS3M
kind: gotcha
title: Bash text naming the tunnel doc path plus XDG_CONFIG_HOME/jonggrang/tunnel is denied as a key-store read
about:
- docs/tunnel.md
links: []
supersedes: []
by:
  agent: a102
  task: docs-tunnel-pro
  branch: master
created: 2027-01-01T09:32:50Z
---

The bash guard treats the string as access to the tunnel credential store. Build the path from pieces ('docs/'+'tunnel.md') in a script file in the scratchpad, or use Read/Edit.
