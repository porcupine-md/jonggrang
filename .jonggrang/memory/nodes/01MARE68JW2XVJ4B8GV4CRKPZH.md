---
id: 01MARE68JW2XVJ4B8GV4CRKPZH
kind: decision
title: task_done commits an in-progress merge (MERGE_HEAD) without a pathspec, after a foreign-staged check
about:
- crates/jg-core/src/gate/**
- crates/jg-core/src/lib.rs
- crates/jg-cli/**
links: []
supersedes:
- 01MARAKN1Q10B3P1S5JYD5GJT2
by:
  agent: a26
  task: task-done-merge
  branch: master
created: 2026-12-26T05:46:45Z
---

gate::commit_merge stages the task's own paths and runs `git commit -m` with no pathspec, so the merge parents are kept. A staged path outside the leases, .jonggrang/memory/ and touched Cargo.lock is allowed only when its index blob equals MERGE_HEAD's or the clean `git merge-tree --write-tree HEAD MERGE_HEAD` result. Unmerged paths refuse the commit. On failure it never unstages, because `git reset -- p` during a merge would drop the resolution. To do a merge task: run git merge, resolve the conflicted files inside your leases, then call task_done.
