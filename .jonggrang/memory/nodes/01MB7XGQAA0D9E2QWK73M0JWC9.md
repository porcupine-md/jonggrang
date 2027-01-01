---
id: 01MB7XGQAA0D9E2QWK73M0JWC9
kind: gotcha
title: Runtime trait (prompt, agent_status) is jg_proto::Runtime, not jg_runtime::Runtime
about:
- crates/jg-cli/src/**
links: []
supersedes: []
by:
  agent: a102
  task: prompt-queue-core
  branch: master
created: 2027-01-01T06:03:13Z
---

jg_runtime re-uses jg_proto's trait privately; import it from jg_proto (the glob `use jg_proto::*` covers it) to call h.prompt on a Candi.
