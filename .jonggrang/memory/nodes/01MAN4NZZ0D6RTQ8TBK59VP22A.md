---
id: 01MAN4NZZ0D6RTQ8TBK59VP22A
kind: fact
title: Record attach --remote demos with a private sshd on 127.0.0.1 and a ForceCommand env wrapper, never l4
about:
- scripts/demo/**
- docs/remote.md
- e2e/**
links: []
supersedes: []
by:
  agent: a6
  task: anim-onboard-remote
  branch: master
created: 2026-12-24T23:02:51Z
---

Run /usr/sbin/sshd -f <tmp>/sshd_config as your own user (UsePAM no, StrictModes no, HostKey and AuthorizedKeysFile in tmp, ForceCommand script exporting the remote XDG_CONFIG_HOME, XDG_STATE_HOME, XDG_RUNTIME_DIR, TMPDIR, PATH, then exec sh -c "$SSH_ORIGINAL_COMMAND"). On the local side, put an ssh wrapper first on PATH that drops candi's -F and uses your own config (Host alias, IdentitiesOnly, UserKnownHostsFile pre-filled via HostKeyAlias).
