---
id: 01MB8S5T5GRDEZCMW72EPS6BA0
kind: gotcha
title: 'Claude Code acceptEdits auto-approves mkdir/touch/rm -rf/mv in cwd: never use it for an `--ask` launch'
about:
- crates/jg-hook/src/harness/claude.rs
- crates/jg-hook/src/harness/mod.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a102
  task: ask-bash-prompts
  branch: master
created: 2027-01-01T14:06:35Z
---

Verified with claude 2.1.336: `--permission-mode acceptEdits -p` ran `mkdir x && rm -rf x` with no prompt. `up --ask` now uses `--permission-mode default` plus `--allowedTools [mcp__jonggrang] Edit(/<root>/**)`. `Edit(//abs/**)` covers Write too; Claude still asks for .claude/ and .git/ edits and for paths outside the project. `--allowedTools` is variadic: keep it a single flag followed by another option.
