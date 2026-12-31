---
id: 01MB62AFW4TRD0GEBKW7JDT5TX
kind: convention
title: Regenerate the API spec in a scratch copy (HEAD + your files) when others have uncommitted operator_spec changes
about:
- crates/jg-cli/src/mcpspec.rs
- docs/api/jonggrang-api.json
- docs/api.md
- sdk/ts/src/tools.gen.ts
- sdk/python/src/jonggrang_sdk/_tools.py
- crates/jonggrang-sdk/src/api/generated.rs
links: []
supersedes: []
by:
  agent: a88
  task: t23
  branch: master
created: 2026-12-31T12:48:42Z
---

The task_done gate builds HEAD plus your touched files, so generated files must match that tree, not the shared one. Run `git archive HEAD | tar -x -C target/<task>-gen`, copy your files in, then run there with CARGO_TARGET_DIR=<repo>/target: `JG_UPDATE_SPEC=1 cargo test -p jg-cli mcpspec`, `python3 crates/jonggrang-sdk/gen/gen_api.py`, `node sdk/ts/scripts/gen.mjs`, `python3 -I sdk/python/scripts/gen.py`. Copy docs/api.md, docs/api/jonggrang-api.json, generated.rs, sdk/c/src/jg_api.*, sdk/ts/src/tools.gen.ts and sdk/python/src/jonggrang_sdk/_tools.py back (lease them first), and run the gate there too.
