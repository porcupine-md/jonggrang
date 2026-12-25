---
id: 01MAPWTWGRHY5M40Q81B9YSN1V
kind: gotcha
title: 'Filming a live team: the lead stops idle workers within seconds, so quote or film a worker while its task runs'
about:
- scripts/demo/**
- docs/**
links: []
supersedes: []
by:
  agent: a12
  task: anim-quote-guide
  branch: master
created: 2026-12-25T15:24:12Z
---

With an empty queue the lead calls agent_stop right after a task is done. A real claude worker also runs the test part of a slow gate itself and skips the sleep, so a 'sleep N' in accept only holds the pane during task_done. Run `jonggrang up && clear && jonggrang attach` as one line, or the lead has already added workers before you attach. Below 140x35 candi goes compact and moves the board to its own tab.
