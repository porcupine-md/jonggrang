---
id: 01MB5NXT9KHVVZXSPK2BH0R5BK
kind: module
title: 'Peer board reads: board_get/board lines on the live link, PeerState::board, Inbox::board, board_view'
about:
- crates/jg-tunnel/src/peer.rs
- crates/jg-tunnel/src/ctl/peers.rs
- crates/jg-tunnel/src/daemon/peers.rs
- crates/jg-link/src/peer.rs
- crates/jg-cli/src/peer/**
- crates/jg-cli/src/board.rs
links: []
supersedes: []
by:
  agent: a83
  task: peer-board-2
  branch: master
created: 2026-12-31T09:12:04Z
---

Feature `board` in the hello; send board_get only when both have it (an older peer decodes an unknown type as an envelope and drops the link). Not stored/acked/rate-limited; PeerState tracks pending reads per live link token (link_up/link_down). Serving: jg_tunnel::peer::serve_board(peer, inbox, project) -> Inbox::board (LedgerPeerIo -> jg_link::peer::board_json) -> board_view allowlist (agents=false). Empty project = every project in scope as {boards:[..]}. Client: Daemon::peer_board / ctl {op:peer_board}; CLI in crates/jg-cli/src/peer/board.rs.
