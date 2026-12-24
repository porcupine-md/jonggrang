# Remote teams (SSH)

A team can run on another machine (start it there with `jonggrang up`) and
be attached to from here over SSH:

```bash
jonggrang attach --remote me@buildbox                   # session: this project's directory name
jonggrang attach --remote me@buildbox --session my-proj

jonggrang machine add me@buildbox --label buildbox      # save it
jonggrang machine list
jonggrang machine rm <profile-id>                       # also: status, reconnect, rename, enable, disable
```

The remote side runs the same `jonggrang` binary, as `jonggrang runtime …`.
If the remote host has no compatible `jonggrang` on its PATH, `~/.local/bin`
or `~/.cargo/bin`, the first interactive attach offers to copy this binary to
`~/.local/bin/jonggrang`. Nothing is downloaded, and nothing named `candi` or
`herdr` is needed or installed. The remote must be the same OS and CPU
architecture as this machine; otherwise set `CANDI_REMOTE_BINARY` to a
matching `jonggrang` build. SSH uses your own keys, `~/.ssh/config` and
ssh-agent.
