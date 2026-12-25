---
id: 01MAPPV72PNAWVECW70EH6CKA2
kind: gotcha
title: jonggrang.exec from the candi client has no stdin and a strict allowlist
about:
- candi/src/api/schema/jonggrang.rs
- candi/src/client/shell/jonggrang.rs
links: []
supersedes: []
by:
  agent: a6
  task: quote-to-lead
  branch: master
created: 2026-12-25T13:39:31Z
---

Pass data as single `--flag=value` args (a value starting with '-' then can't become a flag) and add the exact shape to candi/src/api/schema/jonggrang.rs jonggrang_exec_allowed with a test. run_jonggrang_job shows the last two stdout lines as the success toast; run_jonggrang puts all args in its title, so never use it for large text.
