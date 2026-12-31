---
id: 01MB5M9AQV25AHD6KD07ENDCYM
kind: module
title: 'Peer control-socket ops: peers, peer_invite, peer_add (jg-tunnel ctl/peers.rs); CLI in jg-cli peer.rs'
about:
- crates/jg-tunnel/src/ctl.rs
- crates/jg-tunnel/src/ctl/**
- crates/jg-cli/src/peer.rs
- crates/jg-cli/src/peer/**
- e2e/*peer*
links: []
supersedes: []
by:
  agent: a81
  task: peer-cli-2
  branch: master
created: 2026-12-31T08:43:24Z
---

peer_invite: first line {code,ticket,ttl,host_id,name[,lite]}, then {request} answered with {approve,reason}, then {paired:Peer} or {closed}. peer_add: {ticket | lite+host, code, name_here, name_there, transport} gets {offered} answered with {granted,projects} or {deny}, then {paired} or {error}. peers: [{id,online,queued}]. CLI core fns for tests and e2e: Invite::open/wait, add_opts + add_with(dir, opts, decide), rows, remove/set_mode/set_scope/log, all taking a TunnelDir.
