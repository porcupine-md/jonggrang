---
id: 01MASBZYTJMBT4CVJ309EPAWQM
kind: fact
title: 'jonggrang.dev #open-project scene: open-project.js, a plain DOM/CSS timeline loaded like team-scene'
about:
- .jonggrang/site/**
links: []
supersedes: []
by:
  agent: a39
  task: site-picker
  branch: master
created: 2026-12-26T14:27:35Z
---

Scenes are {dur, cap, init, steps:[[t, fn]]}; go(i) rebuilds the start state with transitions off (.op-instant). Reduced motion never loads the JS and keeps the .op-static 4-panel diagram; noscript shows project-picker-picker.png. It reuses .ts-head/.ts-frame/.ts-bar/.ts-play/.ts-dot styles; its own CSS is the .op-* block before </style>.
