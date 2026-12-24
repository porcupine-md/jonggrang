---
id: 01MAEWF5JY4PFZQGJVS3T1E1K3
kind: gotcha
title: Hook secret guard denies Bash commands containing the word 'Identity'
about:
- crates/jg-hook/**
- crates/jg-proto/src/lib.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: agent-identity
  branch: master
created: 2026-12-22T12:43:52Z
---

block-secret-commands matches the SSH key pattern (^|/)identity on command tokens, so `grep -n "pub struct Identity" …` is denied. Search with a different token (e.g. "struct Ident") or use the Read tool.
