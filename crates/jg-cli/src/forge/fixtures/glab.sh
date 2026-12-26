#!/bin/sh
# A fake glab for the forge tests: `glab api PATH` prints api/<PATH with
# every / ? & = : turned into _>.json from $FAKE_GLAB_DIR (default: this
# script's directory); other calls are only logged to calls.log there.
d="${FAKE_GLAB_DIR:-$(dirname "$0")}"
echo "$*" >> "$d/calls.log"
case "$1" in
  --version) echo "glab 1.50.0 (fake)" ;;
  auth)
    if [ -f "$d/logged-out" ]; then echo "not logged in" >&2; exit 1; fi
    echo "Logged in (fake)" ;;
  api)
    f="$d/api/$(printf '%s' "$2" | tr '/?&=:' '_____')"
    if [ -f "$f.json" ]; then cat "$f.json"
    elif [ -f "$f.txt" ]; then cat "$f.txt"
    else echo "glab: 404 Not Found ($2)" >&2; exit 1; fi ;;
  issue)
    case "$2" in
      note|close) exit 0 ;;
    esac
    echo "fake glab: $*" >&2; exit 2 ;;
  mr)
    case "$2" in
      note) exit 0 ;;
      create) echo "Creating merge request"; echo "https://gitlab.com/g/p/-/merge_requests/9" ;;
      *) echo "fake glab: $*" >&2; exit 2 ;;
    esac ;;
  *) echo "fake glab: unknown call: $*" >&2; exit 2 ;;
esac
