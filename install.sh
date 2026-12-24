#!/bin/sh
# Install the jonggrang release binary (Linux, macOS).
#
#   curl -fsSL https://raw.githubusercontent.com/porcupine-md/jonggrang/main/install.sh | sh
#
# Environment:
#   JONGGRANG_VERSION        release tag to install, e.g. v0.30.0 (default: latest)
#   JONGGRANG_INSTALL_DIR    where to put the binary (default: $HOME/.local/bin)
#   JONGGRANG_DOWNLOAD_BASE  releases base URL (default:
#                            https://github.com/porcupine-md/jonggrang/releases);
#                            assets are fetched from <base>/latest/download/<asset>
#                            or <base>/download/<tag>/<asset>
#   JONGGRANG_NO_ONBOARD=1   do not offer to run `jonggrang onboard` afterwards
#
# On a terminal (also with curl | sh: the answer is read from /dev/tty) the
# installer then asks whether to run `jonggrang onboard`; without one it only
# prints the hint.
#
# No sudo: the install dir must be writable by you. To build from source
# instead, run scripts/install.sh from a checkout.
#
# Everything runs inside main(), so a truncated download does nothing.

set -eu

main() {
    base="${JONGGRANG_DOWNLOAD_BASE:-https://github.com/porcupine-md/jonggrang/releases}"
    base="${base%/}"
    dir="${JONGGRANG_INSTALL_DIR:-${HOME:?HOME is not set}/.local/bin}"
    version="${JONGGRANG_VERSION:-}"

    platform="$(detect_platform)" || exit 1
    asset="jonggrang-$platform.tar.gz"

    if [ -n "$version" ]; then
        case "$version" in
            v*) ;;
            *) version="v$version" ;;
        esac
        url="$base/download/$version"
        label="$version"
    else
        url="$base/latest/download"
        label="latest"
    fi

    tmp="$(mktemp -d 2>/dev/null || mktemp -d -t jonggrang)"
    trap 'rm -rf "$tmp"' EXIT
    trap 'rm -rf "$tmp"; exit 130' INT TERM

    say "downloading $asset ($label)"
    download "$url/$asset" "$tmp/$asset"
    download "$url/SHA256SUMS" "$tmp/SHA256SUMS"

    verify "$tmp" "$asset"

    mkdir "$tmp/x"
    tar -xzf "$tmp/$asset" -C "$tmp/x" ||
        die "could not extract $asset"
    [ -f "$tmp/x/jonggrang" ] ||
        die "$asset does not contain a 'jonggrang' binary"

    mkdir -p "$dir" || die "could not create $dir"
    staged="$dir/.jonggrang.install.$$"
    # Copy beside the target, then rename: a running jonggrang keeps its old
    # inode, and the target is never half-written.
    if ! cp "$tmp/x/jonggrang" "$staged" 2>/dev/null; then
        rm -f "$staged"
        die "cannot write to $dir (set JONGGRANG_INSTALL_DIR to a directory you own)"
    fi
    chmod 0755 "$staged"
    if [ "$(uname -s)" = Darwin ] && command -v xattr >/dev/null 2>&1; then
        xattr -d com.apple.quarantine "$staged" >/dev/null 2>&1 || true
    fi
    mv -f "$staged" "$dir/jonggrang" || {
        rm -f "$staged"
        die "could not move the binary into $dir"
    }

    say "installed $dir/jonggrang"
    "$dir/jonggrang" --version || die "installed binary does not run"

    case ":${PATH:-}:" in
        *":$dir:"*) ;;
        *)
            say ""
            say "$dir is not on your PATH. Add it, e.g. in ~/.profile:"
            say "  export PATH=\"$dir:\$PATH\""
            ;;
    esac
    say "upgrade later with: jonggrang update"

    offer_onboard "$dir/jonggrang"
}

# Ask to run onboarding when there is a terminal to ask on. With curl | sh
# stdin is the script, so the answer comes from /dev/tty.
offer_onboard() {
    if [ "${JONGGRANG_NO_ONBOARD:-}" != 1 ] && [ -t 1 ] &&
        (: </dev/tty) 2>/dev/null; then
        say ""
        printf 'Run onboarding now (checks dependencies, sets up your team)? [Y/n] '
        answer=""
        read -r answer </dev/tty || answer=n
        case "$answer" in
            "" | [Yy] | [Yy][Ee][Ss])
                # Give onboard the real device (e.g. /dev/ttys003), not the
                # /dev/tty alias: macOS kqueue cannot poll the alias.
                # `tty </dev/tty` would only name the alias: ask stdout (a
                # terminal here), then ps for the controlling terminal.
                t="$(tty 0<&1 2>/dev/null)" || t=""
                if [ -z "$t" ] || [ "$t" = /dev/tty ] || [ ! -c "$t" ]; then
                    t="$(ps -o tty= -p $$ 2>/dev/null | tr -d ' ')" || t=""
                    t="/dev/${t#/dev/}"
                fi
                if [ "$t" = /dev/ ] || [ "$t" = /dev/? ] || [ ! -c "$t" ]; then
                    t=/dev/tty
                fi
                exec "$1" onboard <"$t" ;;
        esac
    fi
    say "Next: jonggrang onboard"
}

say() {
    printf '%s\n' "$*"
}

die() {
    printf 'jonggrang install: %s\n' "$*" >&2
    exit 1
}

detect_platform() {
    os="$(uname -s)"
    arch="$(uname -m)"
    case "$os" in
        Linux) os=linux ;;
        Darwin) os=macos ;;
        MINGW* | MSYS* | CYGWIN* | Windows*)
            die "Windows is not supported yet (try WSL)" ;;
        *) die "unsupported OS: $os (supported: Linux, macOS)" ;;
    esac
    case "$arch" in
        x86_64 | amd64) arch=x86_64 ;;
        aarch64 | arm64)
            if [ "$os" = macos ]; then arch=arm64; else arch=aarch64; fi ;;
        *) die "unsupported CPU architecture: $arch (supported: x86_64, aarch64/arm64)" ;;
    esac
    printf '%s-%s\n' "$os" "$arch"
}

download() {
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL --retry 2 -o "$2" "$1" || die "download failed: $1"
    elif command -v wget >/dev/null 2>&1; then
        wget -q -O "$2" "$1" || die "download failed: $1"
    else
        die "need curl or wget to download"
    fi
}

verify() {
    want="$(awk -v a="$2" '$2 == a || $2 == "*" a { print $1; exit }' "$1/SHA256SUMS")"
    [ -n "$want" ] || die "SHA256SUMS has no entry for $2"
    if command -v sha256sum >/dev/null 2>&1; then
        got="$(sha256sum "$1/$2" | awk '{ print $1 }')"
    elif command -v shasum >/dev/null 2>&1; then
        got="$(shasum -a 256 "$1/$2" | awk '{ print $1 }')"
    else
        die "need sha256sum or shasum to verify the download"
    fi
    [ "$got" = "$want" ] ||
        die "checksum mismatch for $2 (expected $want, got $got); not installing"
    say "checksum ok"
}

main "$@"
