#!/bin/sh
# Publish one image or GIF to the blobs repo and print its raw URL.
#
# Usage: scripts/demo/publish-blobs.sh <local-file> <dest-path>
#   scripts/demo/publish-blobs.sh /tmp/out/quickstart.gif jonggrang/quickstart/quickstart.gif
#
# Steps: clone (or update) the blobs repo in a cache dir, copy the file to
# <dest-path>, commit, push to main, print
# https://raw.githubusercontent.com/porcupine-md/blobs/main/<dest-path>.
# Running it again with the same file changes nothing and prints the URL.
# A push that loses a race is rebased and pushed again. It never force-pushes.
# Files over 3 MB are refused.
#
#   BLOBS_REPO   git remote (default git@github.com:porcupine-md/blobs.git)
#   BLOBS_CACHE  local clone (default ${XDG_CACHE_HOME:-~/.cache}/jonggrang-blobs)
set -eu

repo_url="${BLOBS_REPO:-git@github.com:porcupine-md/blobs.git}"
cache="${BLOBS_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/jonggrang-blobs}"
raw="https://raw.githubusercontent.com/porcupine-md/blobs/main"
max=3145728

die() { echo "publish-blobs.sh: $*" >&2; exit 1; }

case "${1:-}" in -h | --help) sed -n '2,15p' "$0"; exit 0 ;; esac
[ $# -eq 2 ] || die "usage: publish-blobs.sh <local-file> <dest-path>"
src="$1"
dest="$2"
[ -f "$src" ] || die "no such file: $src"
case "$dest" in
    /* | *..* | "" | */) die "dest-path must be relative, like jonggrang/<page>/<name>.gif" ;;
esac
size="$(wc -c <"$src" | tr -d ' ')"
[ "$size" -le "$max" ] || die "$src is $size bytes; the limit is 3 MB (shrink it first)"
src="$(cd "$(dirname "$src")" && pwd -P)/$(basename "$src")"

# One publisher at a time per cache dir (several agents share a machine).
mkdir -p "$(dirname "$cache")"
lock="$cache.lock"
i=0
until mkdir "$lock" 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -gt 300 ] && die "lock $lock held for 5 minutes; remove it if no publish is running"
    sleep 1
done
trap 'rmdir "$lock" 2>/dev/null || true' EXIT
trap 'exit 130' INT TERM

G() { git -C "$cache" "$@"; }

if [ ! -d "$cache/.git" ]; then
    rm -rf "$cache"
    git clone -q "$repo_url" "$cache" 2>/dev/null || die "cannot clone $repo_url"
fi
G fetch -q origin
# The cache is this script's own clone: match the remote exactly.
if G rev-parse -q --verify origin/main >/dev/null; then
    G checkout -q -B main origin/main
    G reset -q --hard origin/main
else
    # An empty remote: the first commit starts main.
    G checkout -q --orphan main 2>/dev/null || true
fi
G clean -qfd

mkdir -p "$cache/$(dirname "$dest")"
cp "$src" "$cache/$dest"
G add -- "$dest"
if G rev-parse -q --verify HEAD >/dev/null && G diff --cached --quiet; then
    echo "$raw/$dest"
    exit 0
fi
G commit -q -m "add $dest" -- "$dest"

n=0
until G push -q origin main 2>/dev/null; do
    n=$((n + 1))
    [ "$n" -gt 5 ] && die "push to $repo_url failed 5 times"
    G pull -q --rebase origin main || die "rebase on origin/main failed in $cache"
done
echo "$raw/$dest"
