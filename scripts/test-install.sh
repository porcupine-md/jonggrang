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
    # Records every call's arguments in $JG_FAKE_LOG (when set), so tests can
    # tell whether the installer ran `jonggrang onboard`.
    # Its stdin device goes to $JG_FAKE_LOG.tty (onboard must get the real
    # terminal, e.g. /dev/pts/3, not the /dev/tty alias macOS cannot poll).
    printf '#!/bin/sh\n[ -n "${JG_FAKE_LOG:-}" ] && echo "$*" >>"$JG_FAKE_LOG" && { tty || :; } >"$JG_FAKE_LOG.tty"\necho "jonggrang %s (candi fake)"\n' "$v" >"$t/jonggrang"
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

# 7. onboarding offer. Captured output is no TTY: hint only, onboard not run.
log="$work/fake.log"
d4="$work/bin4"
: >"$log"
out="$(run_install "$d4" JG_FAKE_LOG="$log" </dev/null 2>&1)" || fail "install failed: $out"
echo "$out" | grep -q "Next: jonggrang onboard" || fail "no onboard hint without a TTY: $out"
echo "$out" | grep -q "Run onboarding now" && fail "asked without a TTY: $out"
grep -q '^onboard' "$log" && fail "onboard ran without a TTY"
echo "$out" | grep -q "not on your PATH" || fail "PATH hint lost"
pass "without a TTY: prints 'Next: jonggrang onboard', does not run it"

: >"$log"
out="$(run_install "$d4" JG_FAKE_LOG="$log" JONGGRANG_NO_ONBOARD=1 </dev/null 2>&1)" ||
    fail "install failed: $out"
echo "$out" | grep -q "Next: jonggrang onboard" || fail "no hint with JONGGRANG_NO_ONBOARD=1"
grep -q '^onboard' "$log" && fail "onboard ran with JONGGRANG_NO_ONBOARD=1"
pass "JONGGRANG_NO_ONBOARD=1: hint only"

# With a real pseudo-terminal (util-linux script), when available.
if script -qec true /dev/null >/dev/null 2>&1 </dev/null; then
    on_tty() { # answer [env...] -> runs the installer on a pty, feeding answer
        local a="$1"; shift
        local cmd="env JONGGRANG_DOWNLOAD_BASE='$base' JONGGRANG_INSTALL_DIR='$d4' JG_FAKE_LOG='$log' $* sh '$installer'"
        { sleep 1; printf '%s\n' "$a" 2>/dev/null; sleep 1; } | script -qec "$cmd" /dev/null 2>&1
        return "${PIPESTATUS[1]}"  # the feeder may hit SIGPIPE when nothing reads
    }
    : >"$log"
    out="$(on_tty y)" || fail "tty install failed: $out"
    echo "$out" | grep -q "Run onboarding now" || fail "no onboarding prompt on a TTY: $out"
    grep -q '^onboard$' "$log" || fail "onboard not run after yes: $out"
    stdin_dev="$(cat "$log.tty")"
    case "$stdin_dev" in
        /dev/tty | "not a tty" | "") fail "onboard stdin is '$stdin_dev', not the real terminal device" ;;
    esac
    : >"$log"
    out="$(on_tty "")" || fail "tty install failed: $out"
    grep -q '^onboard$' "$log" || fail "onboard not run on Enter (default yes): $out"
    : >"$log"
    out="$(on_tty n)" || fail "tty install failed: $out"
    grep -q '^onboard' "$log" && fail "onboard ran after no"
    echo "$out" | grep -q "Next: jonggrang onboard" || fail "no hint after no: $out"
    : >"$log"
    out="$(on_tty y JONGGRANG_NO_ONBOARD=1)" || fail "tty install failed: $out"
    echo "$out" | grep -q "Run onboarding now" && fail "asked despite JONGGRANG_NO_ONBOARD=1"
    grep -q '^onboard' "$log" && fail "onboard ran with JONGGRANG_NO_ONBOARD=1 on a TTY"
    pass "on a TTY: asks, runs onboard on yes/Enter (stdin = real device, not /dev/tty), not on no or JONGGRANG_NO_ONBOARD=1"
else
    echo "# skip: no util-linux script(1) for the TTY checks"
fi

echo "all install.sh tests passed"
