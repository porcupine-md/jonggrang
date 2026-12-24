---
id: 01MAHFBSYYZV9GDA2XSB2M76B8
kind: decision
title: 'Harness viability table (adapters B): qodercli, crush, kilo viable; 9 others stay stubs'
about:
- crates/jg-hook/src/harness/**
links: []
supersedes: []
by:
  agent: a11
  task: harness-adapters-b
  branch: master
created: 2026-12-23T12:52:34Z
---

Viable: qodercli (--settings/--mcp-config, Claude hook protocol), crush (CRUSH_GLOBAL_CONFIG + generated crushrc sourcing the user's), kilo (opencode-V1 plugin via KILO_CONFIG_DIR/plugin/, MCP via KILO_CONFIG). Not viable, with the failing criterion (all lack additive launch injection unless noted): cursor (CLI hooks not guaranteed by docs; reported fail-open), devin (--config undocumented), hermes (HERMES_HOME replaces home incl. creds), mastracode (needs a runTui launcher), antigravity (hooks only ~/.gemini/config or .agents), grok (TUI: only GROK_HOME; --plugin-dir is agent-stdio only), letta (hooks deprecated; mods dirs undocumented and replacing), amp (plugins only .amp/ or ~/.config/amp), goose (plugins only ~/.agents or project; GOOSE_PATH_ROOT moves everything). Each stub's module doc has the URLs.
