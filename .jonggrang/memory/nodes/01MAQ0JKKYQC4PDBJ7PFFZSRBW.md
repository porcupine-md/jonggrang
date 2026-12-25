---
id: 01MAQ0JKKYQC4PDBJ7PFFZSRBW
kind: gotcha
title: '`jonggrang doctor` can exceed the 30s step timeout in an e2e sandbox'
about:
- e2e/**
- crates/jg-cli/src/doctor.rs
links: []
supersedes: []
by:
  agent: a11
  task: ci-react
  branch: master
created: 2026-12-25T16:29:35Z
---

Doctor runs candi, harness and remote checks that are slow there. Check feature on/off state through the feature's own status command, as ci status does in e2e/29-ci-react.yaml.
