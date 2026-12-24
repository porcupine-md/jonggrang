---
id: 01MAEXSW7XYPVKH1B61HCKQPEN
kind: gotcha
title: CLI tests must set XDG_CONFIG_HOME (and HOME) to the temp dir
about:
- crates/jg-cli/tests/**
links: []
supersedes: []
by:
  agent: worker-1
  task: team-config-global
  branch: master
created: 2026-12-22T13:07:12Z
---

up/agent read the global team file; without isolating XDG_CONFIG_HOME a developer's ~/.config/jonggrang/jonggrang.yaml changes test results. tests/team.rs and tests/agentcmd.rs point it at <tmp>/.xdg. Command::output gives the child no TTY, so up never prompts in tests.
