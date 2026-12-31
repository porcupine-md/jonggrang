---
id: 01MB5N7SXMRS2HSYV8HPHRXGX7
kind: gotcha
title: Test peer tasks end to end with LedgerPeerIo roots closure, no projects.json needed
about:
- crates/jg-cli/src/peer/**
- crates/jg-link/src/peer*
links: []
supersedes: []
by:
  agent: a81
  task: peer-tasks-2
  branch: master
created: 2026-12-31T09:00:03Z
---

crates/jg-cli/src/peer/tasks_test.rs: LedgerPeerIo::new(Box::new(move || vec![root.clone()])) + Daemon with peer_io; project name = root dir name. Revoke in tests: PeerStore::update(peers_path) remove + daemon.reload_peers() (drop_peer only fires for peers with a started link). Finish a task for a real commit result: git init the root, next_task, record_base, finish.
