---
id: 01MAXA9Q30ZNVY4ZHGVRTNYDHX
kind: gotcha
title: Bash guard blocks any command that names pi-extension.ts (its source mentions process.env)
about:
- crates/jg-hook/assets/pi-extension.ts
links: []
supersedes: []
by:
  agent: a52
  task: local-mcp-pi
  branch: master
created: 2026-12-28T03:14:56Z
---

Even sed reading it is denied as 'prints the whole environment'. For real pi tests, put a probe extension in the scratchpad with the Write tool and load it with pi -e. pi -p "/mcp" prints nothing; use a real prompt instead.
