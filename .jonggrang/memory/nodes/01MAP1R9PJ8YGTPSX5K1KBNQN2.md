---
id: 01MAP1R9PJ8YGTPSX5K1KBNQN2
kind: decision
title: Remote ssh/scp always get -o ForwardAgent=no -o ForwardX11=no via ssh_forwarding_args()
about:
- candi/src/remote/**
links: []
supersedes: []
by:
  agent: a6
  task: remote-security
  branch: master
created: 2026-12-25T07:30:55Z
---

apply_managed_ssh_options, apply_managed_scp_options and shared_control_command all add them, even with manage_ssh_config=false. Any new ssh spawn in candi/src/remote must call apply_forwarding_options or the agent may be forwarded from the user's ~/.ssh/config. Opt-in: remote.forward_agent or CANDI_REMOTE_FORWARD_AGENT=1 (set by jonggrang attach --forward-agent). The value is read once per process through a OnceLock.
