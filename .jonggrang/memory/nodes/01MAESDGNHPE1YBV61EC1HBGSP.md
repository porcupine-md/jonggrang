---
id: 01MAESDGNHPE1YBV61EC1HBGSP
kind: decision
title: 'One binary: jonggrang embeds candi'
about:
- candi/src/lib.rs
- candi/src/main.rs
- crates/jg-cli/src/runtime.rs
- crates/jg-cli/src/main.rs
- scripts/install.sh
links: []
supersedes: []
by:
  branch: master
created: 2026-12-22T11:50:32Z
---

candi (our herdr fork) is a library (candi/src/lib.rs, run(args)). Reach it only via `jonggrang runtime …`; users use `jonggrang up` + `jonggrang attach`. No candi symlink or separate binary: the user wants exactly one binary named jonggrang. Self-exec uses current_exe + runtime (CANDI_BIN_PATH/CANDI_BIN_ARGS).
