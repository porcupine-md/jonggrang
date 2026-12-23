---
id: 01MAHFB07H73VSXMCMHXJP94V6
kind: fact
title: 'Adapters A table: kind | viable | hooks | tools | injection | model/effort'
about:
- crates/jg-hook/src/harness/**
links: []
supersedes: []
by:
  agent: a6
  task: harness-adapters-a
  branch: master
created: 2026-12-23T12:52:08Z
---

omp | yes | Pi extension events (session_stop for stop, before_agent_start reason=prompt) | extension jg_* | --extension <global>/jonggrang.ts (pi-extension.ts patched at launch) | --model + --thinking, all levels
gemini | yes | BeforeTool/AfterTool/BeforeAgent/AfterAgent/SessionStart, decision:deny | MCP mcp_jonggrang_* | env GEMINI_CLI_SYSTEM_SETTINGS_PATH=<global>/settings.json + --skip-trust when yolo | --model; effort via GEMINI_CLI_SYSTEM_DEFAULTS_PATH modelConfigs (minimal..high; off/xhigh/max refused)
qwen | yes | Claude-shaped PreToolUse etc. | MCP mcp__jonggrang__* | env QWEN_CODE_SYSTEM_SETTINGS_PATH (hooks) + --mcp-config <global>/mcp.json + --append-system-prompt | --model; model.reasoningEffort via QWEN_CODE_SYSTEM_DEFAULTS_PATH (minimal refused)
copilot | yes | PascalCase events (VS Code payload, Claude tool names), flat permissionDecision | MCP jonggrang-* | --plugin-dir <global>/plugin + --additional-mcp-config @file (env ${JG_*}) + COPILOT_CUSTOM_INSTRUCTIONS_DIRS | --model, --effort (off=none)
kimi | yes (MCP identity caveat) | [[hooks]] in config, permissionDecision deny for every block | MCP, bare names (prefix "") | --config-file <launch dir>/config.toml (user config + our hooks, 0600) + --mcp-config json + --agent-file ROLE_ADDITIONAL | --model; off=--no-thinking, high=--thinking, others refused
droid | no | Claude-compatible, --settings works | none: MCP only from ~/.factory or .factory/mcp.json | n/a | n/a
