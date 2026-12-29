---
id: 01MB0H53QJPV1KZ5ZQ6VMX04RT
kind: gotcha
title: Operator tool names can shadow SDK helper methods (notify, …)
about:
- sdk/**
links: []
supersedes: []
by:
  agent: a62
  task: sdk-python
  branch: master
created: 2026-12-29T09:12:28Z
---

The spec has a tool named `notify` (and `global` as a param). A generated method mixed into a client class is silently overridden by a helper of the same name. The Python coverage test asserts Operator.<tool> is the generated one, and the JSON-RPC helper is called send_notification.
