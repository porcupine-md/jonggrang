---
id: 01MB5DVCPJR55Y5ACWQGX566MD
kind: fact
title: Changelog deploy to jonggrang.dev went live in ~60-75 s; anoa --port N screenshot <file> works on a headless browser
about:
- .jonggrang/site/**
links: []
supersedes: []
by:
  agent: a79
  task: website-changelog-0-47
  branch: master
created: 2026-12-31T06:50:56Z
---

Poll curl -fsSL '<url>?v=$RANDOM' every 15 s. Screenshot: `anoa --headless --port 93xx --ephemeral --quiet URL & P=$!; sleep 6; anoa --port 93xx screenshot out.png; kill $P`. The 0.47.0 diff link (compare/v0.46.0...v0.47.0) is published before the tag exists, so it 404s until the release is cut.
