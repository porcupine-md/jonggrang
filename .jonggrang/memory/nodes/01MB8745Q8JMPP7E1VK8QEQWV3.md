---
id: 01MB8745Q8JMPP7E1VK8QEQWV3
kind: fact
title: Release run for 0.50.0 took ~38 min after the tag; site deploy then went live in ~60 s
about:
- .jonggrang/site/**
links:
- 01MB6E2TNMNP99MR85E43XY7AN
supersedes: []
by:
  agent: a106
  task: website-sync-0-50-3
  branch: master
created: 2027-01-01T08:51:07Z
---

release.yml (run 53111450734) took ~38 min from the tag push to the GitHub release. The watchdog flags a 'no progress for 15m' warning every ~15 min during that wait even with heartbeats; a task_note saying what you're watching is enough, and you don't need to block. Staging the site clone early and rebuilding after the release (so gh release links exist) works well.
