---
id: 01MAHKYANMC85W3NQ9BVQ0V8QD
kind: gotcha
title: A reviewer holding a security claim is read-only via the hook policy `security-review` (jg_hook::review_guard)
about:
- crates/jg-hook/src/review_guard.rs
- crates/jg-hook/src/decide.rs
- crates/jg-hook/tests/security_review.rs
links: []
supersedes: []
by:
  agent: a11
  task: security-reviewer
  branch: master
created: 2026-12-23T14:12:35Z
---

Edits are allowed only to .jonggrang/reviews/<task>/review-output.txt and review-verdicts.txt, and that exception skips the lease guard. Bash is allowlisted by review_guard::check_bash, which rejects ; & > < ` $( and options such as git --output/--ext-diff/-c and rg --pre. When adding a command the security reviewer needs, extend that allowlist and its tests.
