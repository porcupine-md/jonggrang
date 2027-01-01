---
id: 01MB80CAEKB90HN1FPC6FKVA0R
kind: convention
title: 'e2e: drive agent state by piping hook payloads; count deliveries with e2e/tty_log.py'
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a102
  task: desktop-p0-e2e
  branch: master
created: 2027-01-01T06:53:14Z
---

Ledger agent state comes only from hooks: `printf payload | JG_AGENT=<id> jonggrang hook --agent claude prompt_submit|notification|stop|session_start` gives working / needs_input / idle deterministically. A bin/claude wrapper that reports the pane idle to candi (pane.report_agent loop, as in operator-mcp) and execs e2e/tty_log.py lets a scenario count exactly what the board typed (prompts, <esc>). See 52-agent-conversation.yaml.
