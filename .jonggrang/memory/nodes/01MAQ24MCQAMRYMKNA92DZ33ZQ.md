---
id: 01MAQ24MCQAMRYMKNA92DZ33ZQ
kind: gotcha
title: jg-hook's secret patterns miss GitLab tokens (glpat-, glrt- ...); ci::redact adds them
about:
- crates/jg-cli/src/ci.rs
- crates/jg-cli/src/forge/**
links: []
supersedes: []
by:
  agent: a11
  task: forge-gitlab
  branch: master
created: 2026-12-25T16:56:54Z
---

ci::gitlab_token blanks glpat-/glptt-/glrt-/gldt-/glcbt-/glsoat- followed by 20 or more token characters. Keep this in place if redaction moves. A test fixture with `echo $CI_JOB_TOKEN` gets the Bash command denied by the hook as printing a secret: use another variable in fixtures.
