#!/usr/bin/env bash
# Build and install jonggrang (with candi, the runtime, built in: `jonggrang
# runtime …`, and the file viewer: `jonggrang files`) into $PREFIX/bin
# (default ~/.local).
#
#   scripts/install.sh                 # everything
#   PREFIX=/tmp/jg scripts/install.sh  # somewhere else
#   scripts/install.sh jonggrang       # the same, named
#
# Idempotent: rebuilds incrementally and replaces the installed binaries
# atomically (copy to a temp name, then rename), so a running copy keeps going.
# Build output: target/release (jonggrang).
# Separate `candi` and `relief` binaries from older installs ($BIN/candi,
# $BIN/relief) are removed when they are ours.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PREFIX="${PREFIX:-$HOME/.local}"
BIN="$PREFIX/bin"
# Never talk to an inherited herdr session while building or probing.
unset HERDR_SOCKET_PATH

want=("$@")
[ ${#want[@]} -eq 0 ] && want=(jonggrang)
# `candi` and the file viewer (once `relief`) are part of jonggrang now.
for i in "${!want[@]}"; do
  case "${want[$i]}" in candi|relief|files) want[$i]=jonggrang ;; esac
done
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

if has jonggrang; then
  CARGO="$(find_tool cargo "$HOME/.cargo/bin/cargo")" || die "cargo not found (install Rust: https://rustup.rs)"
fi

# `.cargo/config.toml` passes `-Wl,-z,pack-relative-relocs` on Linux.
# Cargo ignores that when `RUSTFLAGS` is set, and an older ld rejects the
# flag. Probe a throwaway link; on failure (or when the caller already set
# `RUSTFLAGS`) make the env match what this linker can do.
linker_has_relr() {
  local cc tmp
  cc="$(command -v cc 2>/dev/null || command -v gcc 2>/dev/null || true)"
  [ -n "$cc" ] || return 1
  tmp="$(mktemp)"
  rm -f "$tmp"
  if echo 'int main(void){return 0;}' | "$cc" -x c - -o "$tmp" -Wl,-z,pack-relative-relocs >/dev/null 2>&1; then
    rm -f "$tmp"
    return 0
  fi
  rm -f "$tmp"
  return 1
}

apply_relr_flags() {
  [ "$(uname -s)" = Linux ] || return 0
  local relr='-C link-arg=-Wl,-z,pack-relative-relocs'
  if linker_has_relr; then
    if [ -n "${RUSTFLAGS+x}" ]; then
      case " $RUSTFLAGS " in
        *pack-relative-relocs*) ;;
        *) export RUSTFLAGS="$RUSTFLAGS $relr" ;;
      esac
    fi
    return 0
  fi
  local out="" w
  for w in ${RUSTFLAGS-}; do
    case "$w" in
      *pack-relative-relocs*) ;;
      *) out="$out $w" ;;
    esac
  done
  export RUSTFLAGS="${out# }"
  say "linker has no -z pack-relative-relocs; building without it"
}

if has jonggrang; then
  apply_relr_flags
  say "building jonggrang (cargo --release)"
  ( cd "$ROOT" && CARGO_TARGET_DIR="$ROOT/target" "$CARGO" build --release -p jg-cli )
  install_bin "$ROOT/target/release/jonggrang" jonggrang
fi

# The old standalone candi binary (ours: `candi --version` says `candi X`).
# Never anything else, and never herdr.
if has jonggrang && [ -e "$BIN/candi" ] && [ ! -d "$BIN/candi" ]; then
  if "$BIN/candi" --version 2>/dev/null | head -n1 | grep -Eq '^candi [0-9]'; then
    rm -f "$BIN/candi"
    say "removed old $BIN/candi (now \`jonggrang runtime\`)"
  else
    say "left $BIN/candi alone: not jonggrang's candi"
  fi
fi

# The old relief file manager (our druk fork: `relief --version` says
# `relief X+jg`). Never anything else, and never an installed druk.
if has jonggrang && [ -e "$BIN/relief" ] && [ ! -d "$BIN/relief" ]; then
  if "$BIN/relief" --version 2>/dev/null | head -n1 | grep -Eq '^relief [0-9.]+\+jg'; then
    rm -f "$BIN/relief"
    say "removed old $BIN/relief (now \`jonggrang files\`)"
  else
    say "left $BIN/relief alone: not jonggrang's relief"
  fi
fi

echo
say "versions"
for b in jonggrang; do
  has "$b" || continue
  printf '  %-10s %s\n' "$b" "$("$BIN/$b" --version 2>/dev/null | head -n1 || echo '?')"
done
case ":$PATH:" in
  *":$BIN:"*) ;;
  *) echo; echo "  note: $BIN is not on PATH; add it so hooks can call \`jonggrang\`." ;;
esac
