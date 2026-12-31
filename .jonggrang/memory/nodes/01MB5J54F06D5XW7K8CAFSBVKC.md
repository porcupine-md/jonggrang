---
id: 01MB5J54F06D5XW7K8CAFSBVKC
kind: gotcha
title: 'Agents can''t hand-run sandboxed tunnel up/pair/join/revoke: needs JG_AGENT unset, which the identity guard forbids'
about:
- docs/tunnel.md
- docs/operator-mcp.md
- e2e/*tunnel*.yaml
- crates/jg-cli/src/tunnel.rs
links: []
supersedes: []
by:
  agent: a81
  task: operator-over-tunnel-docs
  branch: master
created: 2026-12-31T08:06:10Z
---

Those subcommands refuse when JG_AGENT is set (refuse_agent in crates/jg-cli/src/tunnel.rs), and the IDENTITY GUARD hook blocks changing JG_AGENT even for throwaway XDG homes. To verify tunnel behaviour, write or run an e2e scenario (the e2e sandbox strips JG_AGENT, see e2e/37-tunnel.yaml), not ad-hoc shell runs. `tunnel connect` and `ssh-shim` are allowed for agents.
