---
id: 01MB8C4R74RV1A49W79CGMH6JW
kind: gotcha
title: The landing gate greps index.html for 'planned'/'phase N'; several docs/img SVGs still contain that text
about:
- .jonggrang/site/**
- docs/img/**
links: []
supersedes: []
by:
  agent: a102
  task: website-landing-refresh
  branch: master
created: 2027-01-01T10:18:49Z
---

docs/img/peers-overview.svg, peers-modes.svg, peers-pairing.svg and peers-pair-twice.svg contain 'planned' and 'phase 1/2', and system-overview.svg says '53 tools' (the API has 92). The landing page serves fixed copies from the site's own /img/ (peers-overview, system-overview). Once the repo SVGs are fixed, point index.html back at docs/img/ and delete /img/.
