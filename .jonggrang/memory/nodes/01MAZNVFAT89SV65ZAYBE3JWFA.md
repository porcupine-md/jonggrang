---
id: 01MAZNVFAT89SV65ZAYBE3JWFA
kind: gotcha
title: Tests can sandbox the host's local MCP state with JG_LOCAL_MCP_DIR in a wrapper exe
about:
- crates/jg-cli/src/remote/localmcp.rs
links: []
supersedes: []
by:
  agent: a55
  task: tunnel-bridges
  branch: master
created: 2026-12-29T01:15:21Z
---

localmcp_round_trip_through_the_tunnel sets DaemonConfig.exe to a sh wrapper exporting JG_LOCAL_MCP_DIR=<tmp>/srv before exec'ing the built jonggrang, and fwd_root to the same dir; never touches the user's real runtime dir.
