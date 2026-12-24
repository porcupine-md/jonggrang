---
id: 01MAFCE6R9RZ3TCZGMMG53J6J1
kind: gotcha
title: 'Codex: explicit approval/sandbox flags skip the trust prompt but leave the project untrusted (.codex/ layers off)'
about:
- crates/jg-hook/src/harness/codex.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a11
  task: codex-trust
  branch: master
created: 2026-12-22T17:22:58Z
---

Our hooks and MCP live in project .codex/, which Codex loads but disables when the dir is untrusted. Trust without writing ~/.codex: `-c projects={"<abs path>"={trust_level="trusted"}}` (codex::trust_args). Use one `projects=` key, not projects."<path>".trust_level: Codex splits -c keys on '.'. Codex keys trust by the git repo root first, then cwd; pass both.
