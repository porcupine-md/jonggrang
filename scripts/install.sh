#!/usr/bin/env bash
# Build and install jonggrang, candi and relief into $PREFIX/bin (default ~/.local).
#
#   scripts/install.sh                 # everything
#   PREFIX=/tmp/jg scripts/install.sh  # somewhere else
#   scripts/install.sh jonggrang relief  # only some of them
#
# Idempotent: rebuilds incrementally and replaces the installed binaries
# atomically (copy to a temp name, then rename), so a running copy keeps going.
# Build outputs: target/release (jonggrang), target/candi (candi),
# target/relief/relief (relief, built with bun from vendor/relief).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PREFIX="${PREFIX:-$HOME/.local}"
BIN="$PREFIX/bin"
# Never talk to an inherited herdr session while building or probing.
unset HERDR_SOCKET_PATH

want=("$@")
[ ${#want[@]} -eq 0 ] && want=(jonggrang candi relief)
has() { local x; for x in "${want[@]}"; do [ "$x" = "$1" ] && return 0; done; return 1; }

say() { printf '\033[36m▶\033[0m %s\n' "$*"; }
die() { printf '\033[31merror:\033[0m %s\n' "$*" >&2; exit 1; }

find_tool() {
  local name="$1"; shift
  command -v "$name" 2>/dev/null && return 0
  local c; for c in "$@"; do [ -x "$c" ] && { echo "$c"; return 0; }; done
  return 1
}

install_bin() { # <built file> <name>
  mkdir -p "$BIN"
  local tmp="$BIN/.$2.tmp.$$"
  cp "$1" "$tmp" && chmod 755 "$tmp" && mv -f "$tmp" "$BIN/$2"
  say "installed $BIN/$2"
}

if has jonggrang || has candi; then
  CARGO="$(find_tool cargo "$HOME/.cargo/bin/cargo")" || die "cargo not found (install Rust: https://rustup.rs)"
fi

if has jonggrang; then
  say "building jonggrang (cargo --release)"
  ( cd "$ROOT" && CARGO_TARGET_DIR="$ROOT/target" "$CARGO" build --release -p jg-cli )
  install_bin "$ROOT/target/release/jonggrang" jonggrang
fi

if has candi; then
  say "building candi (cargo --release, target/candi)"
  ( cd "$ROOT/candi" && CARGO_TARGET_DIR="$ROOT/target/candi" "$CARGO" build --release )
  install_bin "$ROOT/target/candi/release/candi" candi
fi

if has relief; then
  BUN="$(find_tool bun "$HOME/.local/bin/bun" "$HOME/.bun/bin/bun")" || die "bun not found (https://bun.sh)"
  say "building relief (bun, vendor/relief)"
  ( cd "$ROOT/vendor/relief" && "$BUN" install --frozen-lockfile >/dev/null && "$BUN" run build >/dev/null )
  built="$(ls -t "$ROOT"/vendor/relief/dist/*/relief 2>/dev/null | head -n1)"
  [ -n "$built" ] || die "relief build produced no binary under vendor/relief/dist"
  mkdir -p "$ROOT/target/relief"
  cp "$built" "$ROOT/target/relief/relief.tmp.$$" && mv -f "$ROOT/target/relief/relief.tmp.$$" "$ROOT/target/relief/relief"
  install_bin "$ROOT/target/relief/relief" relief
fi

echo
say "versions"
for b in jonggrang candi relief; do
  has "$b" || continue
  printf '  %-10s %s\n' "$b" "$("$BIN/$b" --version 2>/dev/null | head -n1 || echo '?')"
done
case ":$PATH:" in
  *":$BIN:"*) ;;
  *) echo; echo "  note: $BIN is not on PATH; add it so hooks can call \`jonggrang\`." ;;
esac
