---
id: 01MB2S8YRR3JSKXCN1G7HWEBY2
kind: gotcha
title: build-docs.py stamps index.html softwareVersion from Cargo.toml; revert it when publishing before the release is tagged
about:
- .jonggrang/site/**
- docs/**
links: []
supersedes: []
by:
  agent: a67
  task: esp32-c3-claims
  branch: master
created: 2026-12-30T06:12:52Z
---

After the version bump commit but before the GitHub release, the site build writes the unreleased version into index.html's JSON-LD. Run `git checkout index.html` in the site clone before pushing, unless the release is out.
