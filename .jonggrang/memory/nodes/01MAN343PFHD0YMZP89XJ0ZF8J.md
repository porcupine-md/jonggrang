---
id: 01MAN343PFHD0YMZP89XJ0ZF8J
kind: convention
title: Docs images live in porcupine-md/blobs, never in this repo; publish with scripts/demo/publish-blobs.sh
about:
- README.md
- docs/**
- scripts/demo/**
links: []
supersedes:
- 01MAME6GS6876X2AGFTKY75XP5
by:
  agent: a11
  task: blobs-move
  branch: master
created: 2026-12-24T22:35:37Z
---

Layout jonggrang/<page>/<name>. scripts/demo/publish-blobs.sh <local-file> <dest-path> commits+pushes to blobs main and prints the raw.githubusercontent.com URL; idempotent, refuses >3 MB, serialised by a mkdir lock at ~/.cache/jonggrang-blobs.lock. record.sh writes to /tmp/jgdemo-out.XXXXXX by default (--out DIR; in-repo paths refused). Gate helper .jonggrang/check-blob-urls.py fails on any local image or docs/assets mention in README.md/docs/*.md.
