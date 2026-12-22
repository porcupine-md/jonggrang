---
id: 01MAEWSTZAQKEYTAAQR3JS169Q
kind: module
title: 'team.rs: jonggrang.yaml model; `up` builds tabs from it'
about:
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/orchestrate.rs
- jonggrang.yaml
links: []
supersedes: []
by:
  agent: worker-1
  task: team-file
  branch: master
created: 2026-12-22T12:49:42Z
---

crate::team::Team {tabs: [TabSpec{name, layout: Preset, board: Board, kind: agents|files|git}], agents: [AgentSpec{name, role, harness, tab}]}. Team::parse validates (errors `jonggrang.yaml line N: agents[i].field: …`, lines via a block-YAML scanner line_of), load/load_or_default/save, with_agents_from_flags(--lead/--workers -> board's agents tab), without_files. EXAMPLE is both init's commented file and default_team(), so the default can't drift. orchestrate::build_agent_tabs: first agents tab = create_workspace (tab renamed via tab.rename), later tabs = tab.create with the first member's env; panes from jg_runtime::layout::plan; files/git tabs via files::open_view_tab.
