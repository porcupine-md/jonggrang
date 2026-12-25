#!/bin/sh
# A fake gh for the ci tests: answers from files in $FAKE_GH_DIR (default:
# this script's directory) and appends each call to calls.log there.
d="${FAKE_GH_DIR:-$(dirname "$0")}"
echo "$*" >> "$d/calls.log"
case "$1 $2" in
  "--version "*) echo "gh version 2.60.0 (fake)" ;;
  "auth status")
    if [ -f "$d/logged-out" ]; then echo "You are not logged into any GitHub hosts." >&2; exit 1; fi
    echo "Logged in (fake)" ;;
  "run list")
    sha=""
    while [ $# -gt 0 ]; do [ "$1" = "--commit" ] && sha="$2"; shift; done
    if [ -f "$d/runs-$sha.json" ]; then cat "$d/runs-$sha.json"; else echo "[]"; fi ;;
  "run view")
    id="$3"
    case "$*" in
      *--log-failed*) cat "$d/log-$id.txt" 2>/dev/null ;;
      *) cat "$d/jobs-$id.json" 2>/dev/null || echo '{"jobs":[]}' ;;
    esac ;;
  "api "*)
    # repos/{owner}/{repo}/collaborators/<login>/permission
    login=$(printf '%s' "$2" | sed 's#.*/collaborators/##; s#/permission$##')
    if [ -f "$d/perm-$login.json" ]; then cat "$d/perm-$login.json"; else echo "HTTP 404" >&2; exit 1; fi ;;
  "pr view")
    if [ -f "$d/pr.json" ]; then cat "$d/pr.json"; else echo "no pull requests found for branch" >&2; exit 1; fi ;;
  *) echo "fake gh: unknown call: $*" >&2; exit 2 ;;
esac
