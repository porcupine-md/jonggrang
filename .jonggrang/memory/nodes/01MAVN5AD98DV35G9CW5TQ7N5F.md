---
id: 01MAVN5AD98DV35G9CW5TQ7N5F
kind: gotcha
title: jonggrang.dev header nav is sized to fit the 1200px container exactly; re-measure when adding a tab
about:
- .jonggrang/site/**
links: []
supersedes: []
by:
  agent: a46
  task: site-overflow
  branch: master
created: 2026-12-27T11:46:17Z
---

At >=1280 the eight numbered tabs use 792 of 795px. The fit block at the end of index.html's <style> steps down at 1279/1100/990/900/760 (numbers, labels, padding, then hides harnesses/commands). Check nav.scrollWidth <= clientWidth at those widths with anoa eval after changing tab labels.
