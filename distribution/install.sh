#!/bin/sh
# candi installer stub.
#
# candi is a local fork of herdr (https://github.com/herdrdev/herdr) used as the
# runtime of Jonggrang v2. It has no hosted release binaries, so this script
# never downloads anything. Build from source instead:
#
#   cargo build --release            # needs zig 0.16 on PATH
#   install -m 0755 target/release/candi ~/.local/bin/candi
#
echo "candi: no hosted releases; build from source (see README.md)" >&2
exit 1
