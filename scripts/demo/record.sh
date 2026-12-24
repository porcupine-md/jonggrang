#!/bin/sh
# Record the README Quickstart demo: quickstart.gif and the stills
# quickstart-{onboard,up,workspace}.png, written to an output dir outside
# this checkout. Publish them with scripts/demo/publish-blobs.sh.
#
# It drives a real jonggrang session in a throwaway sandbox under
# /tmp/jgdemo-<id> (install dir, XDG config/state, the project, a candi
# session and a private tmux server that is the "terminal" being filmed):
#   1. the real install.sh, fed a local release tarball of the binary
#   2. `jonggrang onboard` (Step header, Next, Apply)
#   3. `jonggrang up` in a project (wizard: Default, Session, Apply)
#   4. the workspace: board, lead and worker panes; a task claimed and done
#
# Default: the real claude harness (lead + 1 worker, claude:sonnet@low, one
# tiny task), so it costs a few cents. HOME is kept so claude stays logged
# in; jonggrang's own config never leaves the sandbox (XDG_CONFIG_HOME).
# --fake: every harness is the e2e fake (`jonggrang e2e fake-agent`), with
# a sandbox HOME too: no API keys, no costs, the same flow every time
# (CI, offline). Either way your ~/.config/jonggrang, your candi sessions
# and herdr are never touched.
#
# Needs: tmux, python3, agg (cargo install --locked --git
# https://github.com/asciinema/agg) and uv (stills: Pillow via `uv run`).
# Usage: scripts/demo/record.sh [--fake] [--keep] [--out DIR]
#   --out DIR     output directory (default: a new /tmp/jgdemo-out.XXXXXX)
#   JG_DEMO_BIN   binary to record (default target/release/jonggrang, built
#                 when missing)
#   JG_DEMO_OUT   output directory, same as --out
# Look at every frame before publishing: no account e-mail, token or
# personal path may be on screen.  More: docs/guide.md#regenerating-the-readme-demo
set -eu

here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
out="${JG_DEMO_OUT:-}"
keep=0
fake=0
while [ $# -gt 0 ]; do
    case "$1" in
        --keep) keep=1 ;;
        --fake) fake=1 ;;
        --out)
            [ $# -ge 2 ] || { echo "record.sh: --out needs a directory" >&2; exit 2; }
            out="$2"
            shift
            ;;
        -h | --help) sed -n '2,31p' "$0"; exit 0 ;;
        *) echo "record.sh: unknown argument $1" >&2; exit 2 ;;
    esac
    shift
done
[ -n "$out" ] || out="$(mktemp -d /tmp/jgdemo-out.XXXXXX)"
case "$out" in /*) ;; *) out="$PWD/$out" ;; esac
case "$out/" in
    "$repo"/*) echo "record.sh: --out must be outside this checkout (images live in porcupine-md/blobs)" >&2; exit 2 ;;
esac
mkdir -p "$out"
case "$(cd "$out" && pwd -P)/" in
    "$repo"/*) rmdir "$out" 2>/dev/null; echo "record.sh: --out must be outside this checkout (images live in porcupine-md/blobs)" >&2; exit 2 ;;
esac

# candi turns compact mode on below 140x35 (auto_compact_width/height).
cols=144
rows=38

need() { command -v "$1" >/dev/null 2>&1 || { echo "record.sh: needs $1 ($2)" >&2; exit 1; }; }
need tmux "apt install tmux"
need python3 "python3"
need agg "cargo install --locked --git https://github.com/asciinema/agg"
need uv "https://docs.astral.sh/uv/ (for Pillow, to write the PNG stills)"
real_claude=""
if [ "$fake" = 0 ]; then
    real_claude="$(command -v claude || true)"
    [ -n "$real_claude" ] || { echo "record.sh: claude not found (or use --fake)" >&2; exit 1; }
fi

bin="${JG_DEMO_BIN:-$repo/target/release/jonggrang}"
if [ ! -x "$bin" ]; then
    (cd "$repo" && cargo build --release -p jg-cli)
fi
bin="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"

id="$(od -An -N3 -tx1 /dev/urandom | tr -d ' \n')"
base="/tmp/jgdemo-$id"
sock="jgdemo-$id"
mkdir -p "$base"
base="$(cd "$base" && pwd -P)"
T() { tmux -L "$sock" "$@"; }

cleanup() {
    set +e
    [ -n "${cap_pid:-}" ] && kill "$cap_pid" 2>/dev/null
    if [ -x "$base/bin/jonggrang" ]; then
        for s in $(E "$base/bin/jonggrang" runtime session list 2>/dev/null | awk 'NR>1 {print $1}'); do
            E "$base/bin/jonggrang" runtime session stop "$s" >/dev/null 2>&1
        done
    fi
    T kill-server 2>/dev/null
    # Every process started inside the sandbox carries JGDEMO=<base>.
    for p in /proc/[0-9]*; do
        if tr '\0' '\n' 2>/dev/null <"$p/environ" | grep -qx "JGDEMO=$base"; then
            kill "${p#/proc/}" 2>/dev/null
        fi
    done 2>/dev/null
    if [ "$keep" = 1 ]; then echo "kept $base"; else rm -rf "$base"; fi
}
trap cleanup EXIT
trap 'exit 130' INT TERM

# --- the sandbox -----------------------------------------------------------
proj="$base/demo-app"
if [ "$fake" = 1 ]; then home="$base/home"; else home="$HOME"; fi
mkdir -p "$base/bin" "$base/config" "$base/state" "$base/records" "$base/home" \
    "$base/release/latest/download" "$base/frames"
# A debug candi keeps its sessions under candi-dev, jg-runtime looks under
# candi: one directory for both (as the e2e sandbox does).
for d in config state; do
    mkdir -p "$base/$d/candi-dev"
    ln -s "$base/$d/candi-dev" "$base/$d/candi"
done

if [ "$fake" = 1 ]; then
    # `claude --version` answers; anything else runs the e2e fake agent (it
    # works the board through its own `jonggrang mcp`).
    for kind in claude pi; do
        cat >"$base/bin/$kind" <<EOF
#!/bin/sh
case "\${1:-}" in --version) echo "$kind (demo fake)"; exit 0 ;; esac
exec "$base/bin/jonggrang" e2e fake-agent --kind $kind -- "\$@"
EOF
        chmod 0755 "$base/bin/$kind"
    done
else
    # The real claude, found first on PATH under a neutral path.
    printf '#!/bin/sh\nexec %s "$@"\n' "$real_claude" >"$base/bin/claude"
    chmod 0755 "$base/bin/claude"
fi

# `curl …/install.sh` prints this checkout's install.sh; the installer then
# downloads the local release (JONGGRANG_DOWNLOAD_BASE, file://) into
# $base/bin (JONGGRANG_INSTALL_DIR).
cat >"$base/bin/curl" <<EOF
#!/bin/sh
for a in "\$@"; do
    case "\$a" in *install.sh) exec cat "$repo/install.sh" ;; esac
done
exec /usr/bin/curl "\$@"
EOF
chmod 0755 "$base/bin/curl"

# Every pane (tmux's and candi's) runs this shell: a plain prompt, none of
# your rc files.
cat >"$base/bashrc" <<EOF
demo_dir() { case "\$PWD" in "$base") echo "~" ;; *) echo "\${PWD##*/}" ;; esac; }
PS1='\[\e[38;5;114m\]\$(demo_dir)\[\e[0m\] \[\e[38;5;245m\]\$\[\e[0m\] '
unset PROMPT_COMMAND
EOF
printf '#!/bin/sh\nexec /bin/bash --noprofile --rcfile %s -i\n' "$base/bashrc" >"$base/bin/demo-shell"
chmod 0755 "$base/bin/demo-shell"

echo "record.sh: packaging $bin"
tmpx="$base/release/x"
mkdir -p "$tmpx"
cp "$bin" "$tmpx/jonggrang"
case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) plat=linux-x86_64 ;;
    Linux-aarch64 | Linux-arm64) plat=linux-aarch64 ;;
    Darwin-x86_64) plat=macos-x86_64 ;;
    *) plat=macos-arm64 ;;
esac
tar -czf "$base/release/latest/download/jonggrang-$plat.tar.gz" -C "$tmpx" jonggrang
rm -rf "$tmpx"
(cd "$base/release/latest/download" &&
    { sha256sum "jonggrang-$plat.tar.gz" 2>/dev/null || shasum -a 256 "jonggrang-$plat.tar.gz"; } >SHA256SUMS)

cat >"$base/gitconfig" <<'EOF'
[user]
	email = demo@jonggrang.invalid
	name = jonggrang demo
[init]
	defaultBranch = main
[commit]
	gpgsign = false
EOF

PATHV="$base/bin:/usr/local/bin:/usr/bin:/bin"
# The environment of everything filmed: nothing inherited (env -i) but
# HOME (real claude: its login), all jonggrang/candi state in the sandbox.
E() {
    env -i HOME="$home" PATH="$PATHV" TERM=xterm-256color LANG=C.UTF-8 LC_ALL=C.UTF-8 \
        SHELL="$base/bin/demo-shell" USER=demo LOGNAME=demo \
        XDG_CONFIG_HOME="$base/config" XDG_STATE_HOME="$base/state" \
        GIT_CONFIG_GLOBAL="$base/gitconfig" GIT_CONFIG_NOSYSTEM=1 \
        E2E_RECORDS="$base/records" JGDEMO="$base" DISABLE_AUTOUPDATER=1 \
        JONGGRANG_DOWNLOAD_BASE="file://$base/release" JONGGRANG_INSTALL_DIR="$base/bin" \
        "$@"
}

# The project: a tiny Python repo and one small task for the worker.
mkdir -p "$proj/todo" "$proj/tests"
printf '# demo-app\n\nA tiny todo app.\n' >"$proj/README.md"
: >"$proj/todo/__init__.py"
: >"$proj/tests/__init__.py"
(cd "$proj" && E git init -q && E git add -A && E git commit -qm "demo-app: initial")

# The team the global file starts with (onboard shows it; up's Default
# starts it): a lead and one worker, short model and effort.
if [ "$fake" = 1 ]; then spec=claude; else spec=claude:sonnet@low; fi
E "$bin" team set --global --lead "$spec" --worker "$spec" --workers 1 --reviewer none --placement pane >/dev/null

# --- recording -------------------------------------------------------------
E tmux -L "$sock" -f /dev/null new-session -d -s demo -x "$cols" -y "$rows" -c "$base" "$base/bin/demo-shell"
T set -g status off
T set -g default-terminal xterm-256color

# Frames: the tmux screen with colours, every 0.1 s. Each file is named
# <seq>-<seconds>; the seconds are film time: $base/speed (a factor, e.g. 8)
# fast-forwards the stretch while it holds.
echo 1 >"$base/speed"
python3 - "$sock" "$base/frames" "$base/speed" <<'PY' &
import os, subprocess, sys, time
sock, d, speedf = sys.argv[1:4]
prev, n, film, last = None, 0, 0.0, time.time()
while True:
    try:
        s = subprocess.run(["tmux", "-L", sock, "capture-pane", "-e", "-p", "-t", "demo"],
                           capture_output=True, text=True, timeout=5)
    except Exception:
        break
    if s.returncode != 0:
        break
    now = time.time()
    try:
        speed = max(1.0, float(open(speedf).read().strip() or 1))
    except (OSError, ValueError):
        speed = 1.0
    film += (now - last) / speed
    last = now
    if s.stdout != prev:
        prev = s.stdout
        with open(os.path.join(d, "%06d-%.3f" % (n, film)), "w") as f:
            f.write(s.stdout)
        n += 1
    time.sleep(0.1 if speed == 1.0 else 0.4)
PY
cap_pid=$!

screen() { T capture-pane -p -t demo; }
# wait_for REGEX [SECONDS]: until the screen matches.
wait_for() {
    i=0
    lim=$(( ${2:-30} * 10 ))
    while ! screen | grep -Eq "$1"; do
        i=$((i + 1))
        if [ "$i" -gt "$lim" ]; then
            echo "record.sh: timed out waiting for: $1" >&2
            screen >&2
            exit 1
        fi
        sleep 0.1
    done
}
# wait_prompt [SECONDS]: until the shell prompt is the last line on screen.
wait_prompt() {
    i=0
    lim=$(( ${1:-30} * 10 ))
    while ! screen | grep -v '^ *$' | tail -n 1 | grep -Eq "$prompt"; do
        i=$((i + 1))
        if [ "$i" -gt "$lim" ]; then
            echo "record.sh: timed out waiting for the prompt" >&2
            screen >&2
            exit 1
        fi
        sleep 0.1
    done
}
# type_cmd TEXT: typed like a person, then enter.
type_cmd() {
    printf '%s\n' "$1" | fold -w1 | while IFS= read -r c; do
        case "$c" in
            "") T send-keys -t demo Space ;;
            ";") T send-keys -t demo -l '\;' ;;
            *) T send-keys -t demo -l "$c" ;;
        esac
        sleep 0.035
    done
    sleep 0.5
    T send-keys -t demo Enter
}
key() { T send-keys -t demo "$@"; sleep 0.8; }
still() { T capture-pane -e -p -t demo >"$base/still-$1.ans"; }
prompt='\$ *$'

wait_prompt 10
sleep 1
type_cmd "curl -fsSL https://raw.githubusercontent.com/porcupine-md/jonggrang/main/install.sh | sh"
wait_for 'Run onboarding now' 60
sleep 1.5
type_cmd "y"
wait_for 'Step 1 of 6' 30
sleep 3
still onboard
key Enter          # Next: Harnesses
wait_for 'Step 2 of 6' 10
sleep 2
key Enter          # Next: Team
wait_for 'Step 3 of 6' 10
sleep 2.5
key n
key n
key n              # the Summary
wait_for 'Step 6 of 6' 10
sleep 2.5
key Tab
key Tab            # focus Apply
key Enter          # Apply
wait_prompt 10
sleep 1

# The fake worker only appends a line: its gate checks that, slowly enough
# for the board to show the gate running.
if [ "$fake" = 1 ]; then gate="sleep 4; grep -q edited todo/fmt.py"; else gate="python3 -m unittest tests.test_fmt"; fi
# The task, queued quietly before `up` (in a real session the lead plans it).
(cd "$proj" && E "$base/bin/jonggrang" up --no-start --no-interactive >/dev/null 2>&1 && rm -f jonggrang.yaml &&
    E "$base/bin/jonggrang" task add --id fmt --title "Todo formatter" \
        --goal 'Create todo/fmt.py with render(items) -> str: one line per item, "[x] 3 buy milk" when done, "[ ] 3 buy milk" otherwise, "(empty)" for no items. Items are dicts {"id": int, "text": str, "done": bool}. Write tests/test_fmt.py with unittest (three short tests). Keep it small.' \
        --paths "todo/fmt.py,tests/test_fmt.py" --accept "$gate" >/dev/null)

# The fake agents never report ready: don't let up wait for them.
upcmd="jonggrang up"
[ "$fake" = 1 ] && upcmd="jonggrang up --settle-secs 1"
type_cmd "clear; cd demo-app && $upcmd"
wait_for 'Who starts' 30
sleep 3
key Enter          # Default
key n              # the Session step
wait_for 'Where the team runs' 10
sleep 3
still up
key n
sleep 2
key w              # Apply: start the team
wait_prompt 150
sleep 2.5
type_cmd "jonggrang attach"
wait_for 'worker-1' 30
sleep 6
echo 8 >"$base/speed"
# Until the task is done (a real claude takes a minute or two).
i=0
until E "$base/bin/jonggrang" --root "$proj" --json task get fmt 2>/dev/null | grep -q '"status": "done"'; do
    i=$((i + 1))
    [ "$i" -gt 600 ] && { echo "record.sh: task fmt not done after 10 minutes" >&2; exit 1; }
    sleep 1
done
echo 1 >"$base/speed"
sleep 3
still workspace
sleep 4

kill "$cap_pid" 2>/dev/null || true
wait "$cap_pid" 2>/dev/null || true
cap_pid=""

# --- render ----------------------------------------------------------------
mkdir -p "$out"
# Your home directory never reaches the film: shown as ~ (e.g. onboard's
# Integrations step names ~/.claude/hooks/…).
real_home="$(cd ~ && pwd -P)"
redact="--redact $real_home=~"
[ "$HOME" != "$real_home" ] && redact="$redact --redact $HOME=~"
# shellcheck disable=SC2086
python3 "$here/frames2cast.py" $redact "$base/frames" "$cols" "$rows" >"$base/quickstart.cast"
for s in onboard up workspace; do
    # shellcheck disable=SC2086
    python3 "$here/frames2cast.py" $redact --still "$base/still-$s.ans" "$cols" "$rows" >"$base/still-$s.cast"
done
# Last check: nothing personal on screen (home path, login name).
me="$(id -un)"
if grep -l -e "$real_home" -e "/$me/" -e "$me@" "$base"/*.cast; then
    echo "record.sh: the casts above show your home path or login name; nothing written" >&2
    exit 1
fi
agg --theme monokai --font-size 14 --fps-cap 12 --idle-time-limit 3 --last-frame-duration 5 \
    "$base/quickstart.cast" "$out/quickstart.gif"
for s in onboard up workspace; do
    agg --theme monokai --font-size 14 --last-frame-duration 1 "$base/still-$s.cast" "$base/still-$s.gif"
    uv run --quiet --no-project --with pillow python3 -c 'import sys; from PIL import Image; Image.open(sys.argv[1]).convert("RGB").save(sys.argv[2], optimize=True)' \
        "$base/still-$s.gif" "$out/quickstart-$s.png"
done
ls -l "$out"/quickstart*
echo "Look at each file, then publish it:"
for f in quickstart.gif quickstart-onboard.png quickstart-up.png quickstart-workspace.png; do
    echo "  scripts/demo/publish-blobs.sh $out/$f jonggrang/quickstart/$f"
done
