---
id: 01MAVZB6EEND9JCA2B2DE63H5F
kind: convention
title: candi machine commands return Result<Done, Fail>; report() prints text or --json
about:
- candi/src/cli/machine.rs
- crates/jg-cli/src/remote.rs
links: []
supersedes:
- 01MAVYCZ9V5AVF7NH4SAQQGG2N
by:
  agent: a47
  task: machine-json
  branch: master
created: 2026-12-27T14:44:15Z
---

In candi/src/cli/machine.rs every subcommand returns Outcome = io::Result<Result<Done, Fail>>; run_machine_command strips --json (split_json) and report() prints text (stdout / stderr, Fail::error prefixes 'error: ') or one JSON doc / {"error"} on stdout. io errors become {"error"} exit 1 under --json. Add new subcommands the same way; keep catalog mutations in *_in(&mut EndpointCatalog) fns so tests need no config dir.
