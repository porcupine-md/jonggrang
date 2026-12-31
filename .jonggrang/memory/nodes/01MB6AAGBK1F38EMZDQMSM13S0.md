---
id: 01MB6AAGBK1F38EMZDQMSM13S0
kind: decision
title: 'Host features: remote clients may read them; changing them stays local'
about:
- crates/jg-mcp/src/operator_host.rs
- crates/jg-mcp/src/operator_spec.rs
links: []
supersedes: []
by:
  agent: a96
  task: api-rule-coverage-2
  branch: master
created: 2026-12-31T15:08:31Z
---

The host group (operator_host.rs) is read-only and cut to the operator's project scope. tunnel_status drops the ticket. tunnel_devices is control+full only, like host_info's device names. Pairing, revoke and mode (tunnel and peer), forward, cp and connect (client-side streams), autostart enable/disable, clean and open stay local; FEATURES' local_only column says why. Add a tool for one of these only with a confirm, and only after rethinking the threat model.
