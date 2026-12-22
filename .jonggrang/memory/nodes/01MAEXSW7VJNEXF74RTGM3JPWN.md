---
id: 01MAEXSW7VJNEXF74RTGM3JPWN
kind: decision
title: 'Team config: project or global jonggrang.yaml, chosen by up; none = lead alone'
about:
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: team-config-global
  branch: master
created: 2026-12-22T13:07:12Z
---

team::choose(root, --config, tty, ask): --config project|global|<path> wins (missing file = error); else project+global both present -> ask on terminal (no TTY -> project); one -> it; none -> Source::Default (Team::default_team = EXAMPLE: lead only, max_agents 6). Global = $XDG_CONFIG_HOME/jonggrang/jonggrang.yaml else ~/.config/jonggrang/. up records the chosen path as runtime.json "team_config"; Team::load_or_default/save use Team::active_path (recorded, else project, else global), so agent add --save and layout --save write the file the running team came from.
