---
id: 01MB8KYHC0AJE9234DCFJ0FB0G
kind: decision
title: --ask pre-allows jonggrang MCP tools with a per-run `--allowedTools mcp__jonggrang`, not the settings.json
about:
- crates/jg-cli/src/orchestrate.rs
- crates/jg-hook/src/harness/mod.rs
- crates/jg-hook/src/harness/claude.rs
links: []
supersedes: []
by:
  agent: a108
  task: ask-preallow-jonggrang-tools-2
  branch: master
created: 2027-01-01T12:35:14Z
---

The Claude launch settings.json lives in a global dir keyed by binary and is shared by yolo and --ask launches, and it is skipped entirely when `jonggrang init` installed project files. So the allow rule is a CLI arg added in orchestrate::agent_args_with when !yolo && ask.allow_jonggrang_tools. It comes right after `--permission-mode acceptEdits` and is always followed by a flag, because claude's --allowedTools is variadic and would otherwise swallow the next positional argument.
