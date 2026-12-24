#!/usr/bin/env bash
# Offline test for install.sh: a fake release laid out like GitHub's
# (<base>/latest/download/<asset>, <base>/download/<tag>/<asset>), served over
# HTTP by python3 when available, else as file:// (curl only).
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
installer="$repo/install.sh"
work="$(mktemp -d)"
server_pid=""
cleanup() {
    [ -n "$server_pid" ] && kill "$server_pid" 2>/dev/null || true
    rm -rf "$work"
}
trap cleanup EXIT

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok - $*"; }

# One release dir per tag; each holds every asset of the contract.
make_release() { # dir version
    local d="$1" v="$2" t
    mkdir -p "$d"
    t="$(mktemp -d "$work/build.XXXX")"
    printf '#!/bin/sh\necho "jonggrang %s (candi fake)"\n' "$v" >"$t/jonggrang"
    chmod 0755 "$t/jonggrang"
    for p in linux-x86_64 linux-aarch64 macos-x86_64 macos-arm64; do
        tar -czf "$d/jonggrang-$p.tar.gz" -C "$t" jonggrang
    done
    (cd "$d" && sha256sum jonggrang-*.tar.gz >SHA256SUMS)
}

root="$work/releases"
make_release "$root/latest/download" 0.31.0
make_release "$root/download/v0.30.0" 0.30.0

base="file://$root"
if command -v python3 >/dev/null 2>&1; then
    python3 -u -m http.server 0 --bind 127.0.0.1 --directory "$root" \
        >"$work/server.log" 2>&1 &
    server_pid=$!
    port=""
    for _ in $(seq 1 50); do
        port="$(sed -n 's/.*port \([0-9][0-9]*\).*/\1/p' "$work/server.log" | head -n1)"
        [ -n "$port" ] && break
        sleep 0.1
    done
    [ -n "$port" ] || fail "http server did not start: $(cat "$work/server.log")"
    base="http://127.0.0.1:$port"
fi
echo "# serving fake releases at $base"

run_install() { # install-dir [env...]
    local d="$1"; shift
    env JONGGRANG_DOWNLOAD_BASE="$base" JONGGRANG_INSTALL_DIR="$d" "$@" \
        sh "$installer"
}

# 1. latest
d1="$work/bin1"
out="$(run_install "$d1" 2>&1)" || fail "latest install failed: $out"
[ -x "$d1/jonggrang" ] || fail "binary not installed"
"$d1/jonggrang" --version | grep -q "jonggrang 0.31.0" || fail "wrong latest version"
echo "$out" | grep -q "jonggrang 0.31.0" || fail "installer did not print the version"
echo "$out" | grep -q "not on your PATH" || fail "missing PATH hint"
ls -A "$d1" | grep -qv '^jonggrang$' && fail "stray files left in install dir"
pass "latest release installs and runs, prints version and PATH hint"

# 2. pinned, both spellings; upgrade over an existing binary
for v in v0.30.0 0.30.0; do
    out="$(run_install "$d1" JONGGRANG_VERSION="$v" 2>&1)" || fail "pinned $v failed: $out"
    "$d1/jonggrang" --version | grep -q "jonggrang 0.30.0" || fail "pinned $v: wrong version"
done
pass "JONGGRANG_VERSION pins a release (with or without the v)"

# 3. on PATH: no hint
out="$(run_install "$d1" PATH="$d1:$PATH" 2>&1)" || fail "install failed: $out"
echo "$out" | grep -q "not on your PATH" && fail "PATH hint shown although dir is on PATH"
pass "no PATH hint when the dir is on PATH"

# 4. tampered SHA256SUMS: fails, installs nothing, keeps the old binary
cp "$root/latest/download/SHA256SUMS" "$work/sums.bak"
sed 's/^[0-9a-f]\{8\}/deadbeef/' "$work/sums.bak" >"$root/latest/download/SHA256SUMS"
d2="$work/bin2"
if out="$(run_install "$d2" 2>&1)"; then fail "tampered checksum was accepted: $out"; fi
echo "$out" | grep -q "checksum mismatch" || fail "no checksum error: $out"
[ -e "$d2/jonggrang" ] && fail "binary installed despite bad checksum"
if out="$(run_install "$d1" 2>&1)"; then fail "tampered checksum accepted over existing"; fi
"$d1/jonggrang" --version | grep -q "jonggrang 0.31.0" || fail "existing binary was replaced"
ls -A "$d1" | grep -qv '^jonggrang$' && fail "stray files left after failure"
pass "tampered SHA256SUMS fails closed and installs nothing"

# 5. missing entry in SHA256SUMS
grep -v "jonggrang-linux\|jonggrang-macos" "$work/sums.bak" >"$root/latest/download/SHA256SUMS" || true
if out="$(run_install "$work/bin3" 2>&1)"; then fail "missing checksum entry accepted"; fi
[ -e "$work/bin3/jonggrang" ] && fail "installed without a checksum entry"
cp "$work/sums.bak" "$root/latest/download/SHA256SUMS"
pass "missing checksum entry fails closed"

# 6. platform mapping and refusals, via a fake uname
shim="$work/shim"
mkdir -p "$shim"
try_platform() { # os arch -> prints output, returns installer status
    printf '#!/bin/sh\ncase "$1" in -s) echo %s ;; -m) echo %s ;; esac\n' "$1" "$2" >"$shim/uname"
    chmod +x "$shim/uname"
    run_install "$work/bin-$1-$2" PATH="$shim:$PATH" 2>&1
}
for pair in "Linux aarch64 linux-aarch64" "Linux amd64 linux-x86_64" \
            "Darwin arm64 macos-arm64" "Darwin x86_64 macos-x86_64"; do
    set -- $pair
    out="$(try_platform "$1" "$2")" || fail "$1/$2 failed: $out"
    echo "$out" | grep -q "jonggrang-$3.tar.gz" || fail "$1/$2 did not pick $3: $out"
done
pass "OS/arch map to the contract's asset names"
if out="$(try_platform MINGW64_NT-10.0 x86_64)"; then fail "Windows accepted"; fi
echo "$out" | grep -q "Windows is not supported yet" || fail "no Windows message: $out"
if out="$(try_platform FreeBSD amd64)"; then fail "FreeBSD accepted"; fi
echo "$out" | grep -q "unsupported OS" || fail "no unsupported-OS message: $out"
if out="$(try_platform Linux riscv64)"; then fail "riscv64 accepted"; fi
echo "$out" | grep -q "unsupported CPU" || fail "no unsupported-arch message: $out"
pass "Windows, other OSes and other CPUs are refused clearly"

echo "all install.sh tests passed"
