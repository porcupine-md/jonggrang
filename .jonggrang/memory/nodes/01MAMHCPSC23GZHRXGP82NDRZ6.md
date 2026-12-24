---
id: 01MAMHCPSC23GZHRXGP82NDRZ6
kind: gotcha
title: 'Never pipe into grep -q under set -o pipefail in workflows: the writer''s SIGPIPE fails the step'
about:
- .github/workflows/**
links: []
supersedes: []
by:
  agent: a11
  task: release-version-check-sigpipe
  branch: master
created: 2026-12-24T17:25:44Z
---

grep -q exits on the first match; the writer (strings, security, echo) then gets SIGPIPE and pipefail reports failure, so the check gives a false negative. Write the output to a file or a variable and grep that (grep -q PAT <<<"$var"). The release-version-check-sigpipe gate greps release.yml for 'strings ... | grep ... -q', and that includes comments.
