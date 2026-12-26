#!/bin/sh
# A fake gh for the forge tests: `gh api PATH` prints api/<PATH with every
# / ? & = : { } turned into _>.json from $FAKE_GH_DIR (default: this
# script's directory); writes (`api -X …`, `pr create`, `pr review`) are
# only logged to calls.log there. `pr create` prints a pull request URL.
d="${FAKE_GH_DIR:-$(dirname "$0")}"
echo "$*" >> "$d/calls.log"
case "$1" in
  --version) echo "gh version 2.60.0 (fake)" ;;
  auth)
    if [ -f "$d/logged-out" ]; then echo "not logged in" >&2; exit 1; fi
    echo "Logged in (fake)" ;;
  api)
    if [ "$2" = "-X" ]; then exit 0; fi
    f="$d/api/$(printf '%s' "$2" | tr '/?&=:{}' '_______')"
    if [ -f "$f.json" ]; then cat "$f.json"
    else echo "gh: Not Found (HTTP 404) ($2)" >&2; exit 1; fi ;;
  pr)
    case "$2" in
      create) echo "Creating pull request"; echo "https://github.com/o/r/pull/77" ;;
      review) exit 0 ;;
      *) echo "fake gh: $*" >&2; exit 2 ;;
    esac ;;
  *) echo "fake gh: unknown call: $*" >&2; exit 2 ;;
esac
