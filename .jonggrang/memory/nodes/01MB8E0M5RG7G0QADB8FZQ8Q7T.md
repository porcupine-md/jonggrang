---
id: 01MB8E0M5RG7G0QADB8FZQ8Q7T
kind: decision
title: docs/design/*.md are site pages under /docs/design/; link them as design/x.md
about:
- docs/README.md
- docs/design/**
- docs/*.md
- .jonggrang/site/**
links: []
supersedes:
- 01MB8D82624GKG1X56S3FC04RK
- 01MB8D8263G2NY7F97TAPYNW4X
by:
  agent: a102
  task: docs-pro-links-site-4
  branch: master
created: 2027-01-01T10:51:31Z
---

The site's tools/build-docs.py (jonggrang.dev repo) builds docs/design/*.md as pages named design/<stem> (README becomes design/index.html at /docs/design/). Links resolve relative to each page's folder, so inside design notes ../peers.md works. The old ../docs/design/x.md workaround is obsolete: write design/x.md from docs/*.md, and the gate's sed maps the live twin back to that. Every design page must be listed once in a docs/README.md group (the 'Design notes' group); GROUP_ROW allows one folder level. To add another subfolder, add it to SUBDIRS.
