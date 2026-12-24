---
id: 01MAGN3EMPMJ6NXB60Z8WQY5N9
kind: fact
title: 'Kickoff lifecycle: kickoff:<id> (pending, with `at`) → kickoff.sent:<id> (until the agent acts)'
about:
- crates/jg-cli/src/engine.rs
links: []
supersedes: []
by:
  agent: a11
  task: kickoff-after-add
  branch: master
created: 2026-12-23T05:13:37Z
---

set_kickoff stores {text, candi_name, at}. The board delivers via agent.prompt when readiness is Ready, or types it with pane.send_input once it has been pending at least KICKOFF_STUCK_SECS (60) while candi still says starting. A delivery records kickoff.sent:<id>; if the agent's last_seen does not move past it and it has no task, the board re-sends once after 60 s. agent.kickoff events carry forced/resent flags.
