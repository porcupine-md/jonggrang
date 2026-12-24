# Contributing to candi

candi is a local fork of [herdr](https://github.com/herdrdev/herdr) maintained
inside the Jonggrang v2 repository (see `NOTICE` and `README.md`).

- Work on the `candi` branch; keep commits small and conventional
  (`feat:`, `fix:`, `chore:`, ...).
- Run `cargo test` (zig 0.16 must be on `PATH`) before committing.
- Never reintroduce reads of upstream `HERDR_*` variables, herdr-named paths,
  or network calls to herdr's update/release infrastructure.
- Fixes that are not candi-specific are worth proposing to herdr upstream,
  following herdr's own contribution policy.
