---
id: 01MAFBE2JQAYZFBYBG11GBPWTN
kind: decision
title: Automation firings are deduped through automation.fired events (rule + key), read back from the ledger
about:
- crates/jg-cli/src/automate.rs
links: []
supersedes: []
by:
  agent: a6
  task: automations
  branch: master
created: 2026-12-22T17:05:25Z
---

Keys: gate_failed `<task>#<n>`, task_blocked `<task>@<event seq>`, every `<round unix time>` (also the restart baseline: read from the key, not e.at, so tests can fake time), all_done `<n tasks>:<max updated_at>`. Add a new trigger by choosing a stable key; never keep dedupe state only in State.
