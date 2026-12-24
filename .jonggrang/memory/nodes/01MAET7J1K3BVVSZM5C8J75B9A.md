---
id: 01MAET7J1K3BVVSZM5C8J75B9A
kind: gotcha
title: Bash memory writes are bash-guard, not memory-guard
about:
- crates/jg-hook/src/bashwatch.rs
- crates/jg-hook/src/decide.rs
- crates/jg-hook/tests/policies.rs
links: []
supersedes: []
by:
  agent: worker-2
  task: memory-bash-guard
  branch: master
created: 2026-12-22T12:04:46Z
---

Write/Edit into .jonggrang/memory is policy memory-guard. A managed Bash command that would change memory (redirect, tee, cp, mv, sed -i, rm, dd of=) is blocked pre_tool as bash-guard with a MEMORY GUARD reason; reads stay allowed. split_segments turns every | into a newline, so >| must be hidden before that split or the noclobber redirect is missed. A write the parser cannot see (path inside a script) is caught post_tool because bashwatch walks .jonggrang/memory even when git status skips .jonggrang/ (snapshot files live in .jonggrang/bash). Those paths are not lease-captured.
