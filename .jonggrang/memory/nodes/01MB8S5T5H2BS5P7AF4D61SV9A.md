---
id: 01MB8S5T5H2BS5P7AF4D61SV9A
kind: decision
title: Hooks never return a PreToolUse allow that grants permission; render_json's "allow" is our plugin protocol only
about:
- crates/jg-hook/src/harness/**
links: []
supersedes: []
by:
  agent: a102
  task: ask-bash-prompts
  branch: master
created: 2027-01-01T14:06:35Z
---

Under --ask the harness's own prompt is the check, so a harness-native PreToolUse reply must be deny or empty. Test harness::tests::pre_tool_allow_never_grants_permission enforces this. Pi/opencode/omp/kilo plugins act only on decision=block, so they are exempt.
