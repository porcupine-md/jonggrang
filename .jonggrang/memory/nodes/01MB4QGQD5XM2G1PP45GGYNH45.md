---
id: 01MB4QGQD5XM2G1PP45GGYNH45
kind: decision
title: Open-URL requests travel as a one-shot first frame on candi's client socket, not as an API method
about:
- candi/src/protocol/open_url.rs
- candi/src/server/client_transport.rs
- candi/src/client/open_url.rs
- crates/jg-cli/src/open.rs
links: []
supersedes: []
by:
  agent: a71
  task: jonggrang-open-2
  branch: master
created: 2026-12-31T00:20:38Z
---

`jonggrang open` connects to the CLIENT socket and sends an EndpointControl jonggrang.open.request as the first frame; client_transport handle_open_request answers with jonggrang.open.result. This was chosen because api/** and app/** were leased by another task at the time; an API method could replace it. An older server answers with a failed Welcome, which send_open_request maps to Unsupported, and the CLI then falls back to the local opener.
