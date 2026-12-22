---
id: 01MAFBMSNMGGY6X8M0FG9TYS0C
kind: decision
title: 'Lease overlap is per-segment: same-dir globs with different literal prefixes no longer conflict'
about:
- crates/jg-core/src/glob.rs
- crates/jg-core/src/handoff.rs
links: []
supersedes: []
by:
  agent: a11
  task: glob-overlap-segment
  branch: master
created: 2026-12-22T17:09:05Z
---

glob::overlap compares segments: `**` matches the rest, literal segments must be equal, wildcard segments need compatible literal prefixes (text before first meta). A fully literal glob covers its subtree (implicit `/**`). `*` never crosses `/`, so `*.md` does not overlap `docs/x.md`; use `**/*.md` for repo-wide leases. Globs with `{` fall back to the coarse literal-base check.
