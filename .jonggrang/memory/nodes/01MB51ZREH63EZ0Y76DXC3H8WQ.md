---
id: 01MB51ZREH63EZ0Y76DXC3H8WQ
kind: decision
title: Isolated gates run in fixed slots .git/jg-gate/slot-N (flock on slot-N.lock), reset on take and drop
about:
- crates/jg-core/src/gate/**
- crates/jg-core/tests/gate_isolate.rs
- crates/jg-cli/src/clean.rs
links: []
supersedes: []
by:
  agent: a77
  task: gate-disk-hygiene
  branch: master
created: 2026-12-31T03:23:36Z
---

take_slot locks the first free slot-N.lock (std File::try_lock); a crashed gate's lock dies with it and the next gate resets the slot (checkout --detach --force HEAD + clean -ffdx -e /target). A slot that is no worktree any more is re-added with `worktree add -f`. Slots stay registered worktrees; tests that count worktrees must ignore paths containing /jg-gate/slot-. Legacy <task>-<pid>-<nanos> dirs are removed by `jonggrang clean` (isolate::stale_gate_dirs / remove_stale_gate_dir).
