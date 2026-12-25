#!/usr/bin/env bash
# Check render-formula.sh against fixture-SHA256SUMS.
#
#   bash scripts/homebrew/test-render.sh
#
# Runs ruby -c on the output when ruby is installed.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
render="$here/render-formula.sh"
fixture="$here/fixture-SHA256SUMS"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
out="$work/jonggrang.rb"

fail() {
  echo "test-render: FAIL: $*" >&2
  exit 1
}

# A leading v is stripped.
bash "$render" v1.2.3 "$fixture" > "$out"

expect() {
  grep -Fqx -- "$1" "$out" || fail "missing line: $1"
}

expect 'class Jonggrang < Formula'
expect '  license "MIT"'
expect '  homepage "https://github.com/porcupine-md/jonggrang"'
expect '    bin.install "jonggrang"'
expect '    assert_match version.to_s, shell_output("#{bin}/jonggrang --version")'

base='https://github.com/porcupine-md/jonggrang/releases/download/v1.2.3'
expect "      url \"$base/jonggrang-macos-arm64.tar.gz\""
expect "      url \"$base/jonggrang-macos-x86_64.tar.gz\""
expect "      url \"$base/jonggrang-linux-aarch64.tar.gz\""
expect "      url \"$base/jonggrang-linux-x86_64.tar.gz\""

# Each url is followed by the sha256 of that asset (the fixture uses a
# binary-mode '*' marker for macos-arm64).
pair() {
  local asset="$1" sha="$2" next
  next="$(grep -F -A1 "/$asset\"" "$out" | sed -n 2p)"
  [ "$next" = "      sha256 \"$sha\"" ] || fail "$asset: expected sha256 $sha, got: $next"
}
pair jonggrang-linux-aarch64.tar.gz "$(printf '1%.0s' $(seq 64))"
pair jonggrang-linux-x86_64.tar.gz "$(printf '2%.0s' $(seq 64))"
pair jonggrang-macos-arm64.tar.gz "$(printf '3%.0s' $(seq 64))"
pair jonggrang-macos-x86_64.tar.gz "$(printf '4%.0s' $(seq 64))"

# on_arm / on_intel sit inside the right OS block.
awk '
  /^  on_macos do/ { os = "macos" }
  /^  on_linux do/ { os = "linux" }
  /url / { print os, $2 }
' "$out" > "$work/blocks"
grep -q '^macos .*macos-arm64' "$work/blocks" || fail "macos-arm64 url not in on_macos"
grep -q '^macos .*macos-x86_64' "$work/blocks" || fail "macos-x86_64 url not in on_macos"
grep -q '^linux .*linux-aarch64' "$work/blocks" || fail "linux-aarch64 url not in on_linux"
grep -q '^linux .*linux-x86_64' "$work/blocks" || fail "linux-x86_64 url not in on_linux"

[ "$(grep -c 'sha256 "' "$out")" -eq 4 ] || fail "expected 4 sha256 lines"

# No version line and no #{version}: brew audit --strict calls them redundant.
! grep -q '^  version ' "$out" || fail "formula has a version line"
! grep -Fq '#{version}' "$out" || fail "formula uses #{version}"

if command -v ruby > /dev/null 2>&1; then
  ruby -c "$out" > /dev/null || fail "ruby -c rejects the formula"
fi

# A pipe works as SHA256SUMS_FILE (it can be read only once).
bash "$render" 1.2.3 <(cat "$fixture") | cmp -s - <(bash "$render" 1.2.3 "$fixture") ||
  fail "render from a pipe differs from render from a file"

# Bad input is refused.
if bash "$render" 1.2 "$fixture" > /dev/null 2>&1; then
  fail "accepted version 1.2"
fi
grep -v macos-x86_64 "$fixture" > "$work/partial"
if bash "$render" 1.2.3 "$work/partial" > /dev/null 2>&1; then
  fail "accepted SHA256SUMS without macos-x86_64"
fi

echo "test-render: ok"
