---
id: 01MB0K173D491GRMZMB155RZYH
kind: convention
title: jonggrang.dev build-docs.py copies docs/img/*.svg and docs/api/jonggrang-api.json; asset links stay relative in HTML
about:
- docs/img/**
- docs/api/**
- docs/**
links: []
supersedes: []
by:
  agent: a60
  task: sdk-family-e2e-5
  branch: master
created: 2026-12-29T09:45:18Z
---

ASSETS in tools/build-docs.py (porcupine-md/jonggrang.dev) is copied to the site's docs/; HTML keeps img/… and api/… relative, markdown twins point them at https://jonggrang.dev/docs/…. llms.txt links the spec in 'SDK and protocol'. A new asset kind must be added to ASSETS and is_asset().
