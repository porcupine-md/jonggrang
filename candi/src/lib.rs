use std::io;

pub(crate) const CANDI_ENV_VAR: &str = "CANDI_ENV";
pub(crate) const CANDI_ENV_VALUE: &str = "1";
const NESTED_CANDI_MESSAGES: [&str; 6] = [
    "inception detected. we need to go deeper... said no one ever.",
    "recursion is a pathway to many abilities some consider to be... unnatural.",
    "you were so preoccupied with whether you could, you didn't stop to think if you should. — dr. malcolm",
    "recursive candiing is disabled. somewhere, a call stack breathes a sigh of relief.",
    "recursive descent denied. there is, in fact, such a thing as too much candi.",
    "recursion detected. base case not found. aborting.",
];

mod agent_resume;
mod agent_view_eval;
mod api;
mod app;
mod build_info;
mod checksum;
mod cli;
mod client;
mod config;
mod copy_mode;
mod detect;
mod events;
pub mod graphics_detect;
use ghostty_vt as ghostty;
mod handoff_runtime;
mod input;
mod install_info;
mod integration;
mod ipc;
mod kitty_graphics;
mod layout;
mod logging;
mod metadata_tokens;
mod noninteractive_process;
mod pane;
use ghostty_vt::pane_graphics_files;
mod persist;
mod platform;
mod plugin_command;
mod plugin_installations;
mod plugin_paths;
mod popup_size;
mod protocol;
mod pty;
mod raw_input;
mod remote;
mod render_prof;
mod render_signal;
mod selection;
mod server;
mod session;
mod sound;
mod terminal;
mod terminal_effects;
mod terminal_modes;
mod terminal_notify;
mod terminal_theme;
#[cfg(test)]
mod test_support;
mod thread_spawn;
mod ui;
mod workspace;
mod worktree;

const DEFAULT_CONFIG: &str = r##"# candi configuration
# Place this file at ~/.config/candi/config.toml

# Show the first-run welcome popup on startup. Off by default: the bottom
# hint bar and the prefix+? cheat-sheet show the same guidance.
# onboarding = false

[theme]
# Built-in themes: catppuccin, terminal, tokyo-night, dracula, nord,
#                  gruvbox, one-dark, solarized, kanagawa, rose-pine,
#                  vesper
# name = "catppuccin"

# Follow host terminal light/dark appearance and switch Candi UI themes.
# Existing manual behavior is unchanged unless this is true.
# auto_switch = false
# dark_name = "catppuccin"
# light_name = "catppuccin-latte"

# Override individual color tokens on top of the base theme.
# Accepts: hex (#rrggbb), named colors, rgb(r,g,b), or panel_bg = "reset"
# [theme.custom]
# sidebar_bg = "#181825"
# active_row_bg = "#1e1e2e"
# selection_bg = "#313244"
# panel_bg = "reset"
# accent = "#f5c2e7"
# red = "#ff6188"
# green = "#a6e3a1"

# Layer appearance-specific overrides on top when auto_switch is enabled.
# [theme.custom.light]
# panel_bg = "#eff1f5"
# text = "#4c4f69"
#
# [theme.custom.dark]
# panel_bg = "#1e1e2e"
# text = "#cdd6f4"

[terminal]
# Executable used for new interactive panes.
# Empty means $SHELL, then /bin/sh.
# default_shell = ""

# Startup mode for new interactive pane shells: "auto", "login", or "non_login".
# "auto" uses login shells on macOS and keeps the current behavior elsewhere.
# shell_mode = "auto"

# CWD policy for new panes, tabs, and workspaces when no explicit --cwd is provided.
# Use "follow" to inherit the source pane/workspace, "home" for $HOME,
# "current" for Candi's process directory, or a fixed path such as "~/Projects".
# new_cwd = "follow"

# Pane images (kitty graphics). "auto" asks each attaching terminal and sends
# images only to terminals that support them; true forces them on, false off.
# kitty_graphics = "auto"

[update]
# candi has no self-update of its own: it ships inside jonggrang, so run
# `jonggrang update` (`--check` to only look). `channel` and
# `version_check` are accepted for herdr config compatibility and ignored.

# Ignored by candi: remote agent-detection manifest updates are disabled (no network calls).
# manifest_check = true

[keys]
# Prefix key to enter prefix mode (default: "ctrl+b")
# Examples: "ctrl+b", "f12", "esc", "-"
# Action bindings use explicit syntax: "prefix+n" requires the prefix;
# "ctrl+alt+n" is a direct terminal-mode shortcut.
# Accepted key syntax: plain keys, ctrl/shift/alt/cmd/super modifiers, and special keys like enter/tab/esc/left/right/up/down.
# Named punctuation such as minus, comma, ampersand, plus, and backtick is also accepted.
# Most reliable direct bindings are ctrl+letter, function keys, and explicit modified chords.
# alt+..., cmd/super, and punctuation-with-modifiers may depend on your terminal/tmux setup.
# prefix = "ctrl+b"

# Prefix-mode actions
# help = "prefix+?"
# settings = "prefix+s"
# detach = "prefix+q"
# reload_config = "prefix+shift+r"
# open_notification_target = "prefix+o"
# workspace_picker = "prefix+w"
# goto = "prefix+g"
# new_workspace = "prefix+shift+n"
# new_worktree = "prefix+shift+g"
# open_worktree = ""    # optional, unset by default
# remove_worktree = ""  # optional, unset by default; opens confirmation
# rename_workspace = "prefix+shift+w"
# close_workspace = "prefix+shift+d"
# previous_workspace = "" # optional, unset by default
# next_workspace = ""     # optional, unset by default
# previous_agent = ""     # optional, unset by default
# next_agent = ""         # optional, unset by default
# next_blocked_agent = "prefix+shift+b"  # next blocked agent, cycling (`B`)
# show_board = "prefix+a" # jonggrang board: focus it, or split one off the focused pane
# toggle_board = "prefix+shift+a" # hide the jonggrang board (it keeps running) / show it again
# hide_agent = "prefix+i" # hide the focused jonggrang agent pane (it keeps running)
# show_hidden_agent = "prefix+shift+i" # pick a hidden jonggrang agent to show
# send_to_lead = "prefix+y" # send the last copied selection to the jonggrang lead
# pane_menu = ["prefix+m", "shift+f10", "menu"] # the right-click pane menu, from the keyboard
# sessions = "prefix+shift+s" # session list: status, jump, stop, remove
# activity = "prefix+t"    # Activity: panes blocked, working or finished unseen (OSC 7501)
# focus_agent = ""        # optional indexed binding, e.g. "prefix+alt+1..9"
# remote_image_paste = "ctrl+v" # only active in jonggrang runtime --remote; empty disables raw-key image paste
# new_tab = "prefix+c"
# rename_tab = "prefix+shift+t"
# previous_tab = ["prefix+p", "alt+left"]  # alt/option+left: previous tab (never sent to the pane)
# next_tab = ["prefix+n", "alt+right"]      # alt/option+right: next tab; "prefix+n" alone gives it back
# move_tab_previous = ""   # optional, e.g. "alt+shift+left" moves the tab toward the front
# move_tab_next = ""       # optional, e.g. "alt+shift+right" moves the tab toward the back
# switch_tab = "prefix+1..9"
# switch_workspace = ""   # optional indexed binding, e.g. "prefix+shift+1..9"
# close_tab = "prefix+shift+x"
# rename_pane = "prefix+shift+p"
# edit_scrollback = "prefix+e"
# clear_pane = ""                  # unbound; e.g. "prefix+ctrl+k"
# focus_pane_left = "prefix+h"
# focus_pane_down = "prefix+j"
# focus_pane_up = "prefix+k"
# focus_pane_right = "prefix+l"
# cycle_pane_next = "prefix+tab"
# cycle_pane_previous = "prefix+shift+tab"
# last_pane = ""          # optional, unset by default; bind e.g. "prefix+tab" for global back-and-forth
# split_vertical = "prefix+v"
# split_horizontal = "prefix+minus"
# close_pane = "prefix+x"
# zoom = "prefix+z"       # legacy alias: fullscreen
# resize_mode = "prefix+r"
# resize_pane_left = ""   # optional, e.g. "ctrl+shift+alt+left" resizes without entering resize mode
# resize_pane_down = ""   # optional, e.g. "ctrl+shift+alt+down"
# resize_pane_up = ""     # optional, e.g. "ctrl+shift+alt+up"
# resize_pane_right = ""  # optional, e.g. "ctrl+shift+alt+right"
# toggle_sidebar = "prefix+b"

# Navigate-mode movement. These local shortcuts win while navigate mode is open.
# They are independent from focus_pane_*. Do not include prefix+, esc, enter, tab, or 1..9 here.
# navigate_workspace_up = "up"
# navigate_workspace_down = "down"
# navigate_pane_left = "h"      # left arrow always focuses the pane to the left
# navigate_pane_down = "j"
# navigate_pane_up = "k"
# navigate_pane_right = "l"     # right arrow always focuses the pane to the right

# Custom commands use the same binding syntax.
# type = "shell" runs detached in the background.
# type = "pane" opens a temporary pane and closes it when the command exits.
# type = "popup" opens a session-modal terminal without changing the tab layout.
# Popup width and height accept terminal cells or percentages such as "80%".
# On Windows, command strings run through cmd.exe /d /c.
# [[keys.command]]
# key = "prefix+alt+g"
# type = "popup"
# command = "lazygit"
# width = "80%"
# height = "80%"

# Legacy indexed shortcut config is still parsed for compatibility.
# Prefer switch_tab, switch_workspace, and focus_agent for new configs.
# [keys.indexed]
# tabs = ""       # e.g. "ctrl" makes ctrl+1..9 switch tabs directly
# workspaces = "" # e.g. "ctrl+shift" makes ctrl+shift+1..9 switch workspaces directly
# agents = ""     # e.g. "alt" makes alt+1..9 focus agent rows directly

# Size of the virtual terminal used when no client is attached.
# Attached clients always use their own terminal size.
[server]
# Windows only: allow ordinary same-account clients to control an elevated server.
# Requires a server restart.
# allow_unelevated_clients = false
# headless_cols = 120
# headless_rows = 40

# [worktrees]
# directory = "~/.candi/worktrees"

[ui]
# Sidebar width (auto-scaled based on workspace names, this sets the default)
# sidebar_width = 26

# Minimum sidebar width when expanded (columns)
# sidebar_min_width = 18

# Maximum sidebar width when expanded (columns)
# sidebar_max_width = 36

# Start with the sidebar collapsed. Changes take effect on the next launch.
# sidebar_start_collapsed = false

# Collapsed sidebar presentation: "compact" keeps the narrow status rail, "hidden" uses zero width.
# sidebar_collapsed_mode = "compact"

# Terminal width at or below which Candi uses the mobile single-column layout.
# Increase this for foldables, tablets, or wide phone terminals.
# mobile_width_threshold = 64

# Compact mode on a small terminal (width below auto_compact_width OR height
# below auto_compact_height): the sidebar collapses (unless you toggled it by
# hand) and, in a jonggrang project, `jonggrang compact on` hides the workers
# and moves the board to its own tab. Undone once the terminal is 10 columns /
# 5 rows past the threshold again. The mobile layout takes precedence.
# auto_compact = true
# auto_compact_width = 140
# auto_compact_height = 35

# Capture mouse input for Candi's mouse UI.
# Set false to let the terminal handle normal clicks, such as Cmd-clicking URLs.
# Pane apps like lazygit and btop can still receive mouse when they request it.
# mouse_capture = true

# Automatically copy text selected with the mouse.
# Set false to retain drag or double-click word selection until Ctrl+C,
# or Cmd+C when the host forwards it, copies and clears it.
# copy_on_select = true

# Host cursor policy: "auto", "native", or "drawn".
# "auto" draws Candi's own cursor on native Windows builds and WSL to avoid ConPTY cursor flicker, and uses the native terminal cursor elsewhere.
# "native" always uses the outer terminal cursor. "drawn" always draws Candi's cursor as terminal cell content.
# host_cursor = "auto"

# Optional modifier that forwards right-click hold/drag gestures to pane apps instead of opening Candi's pane menu.
# Empty/off disables this. Shift is intentionally unsupported because terminals commonly reserve Shift+mouse.
# right_click_passthrough_modifier = ""

# Force a full redraw when the outer terminal regains focus.
# Set false to reduce visible flashing when switching back to Candi.
# Trade-off: rare host terminal surface corruption may persist until the next full redraw.
# redraw_on_focus_gained = true

# Pane scrollback lines to scroll per mouse wheel notch.
# mouse_scroll_lines = 3

# Ask for confirmation before closing a workspace
# confirm_close = true

# Ask for a tab name before creating a new tab.
# Set false to create tabs immediately with generated names.
# prompt_new_tab_name = true

# Ask for a workspace name before interactive creation.
# prompt_new_workspace_name = false

# A new workspace opens the "Open project" picker: recent jonggrang projects,
# Browse folder…, New project… and Empty shell (the old behaviour).
# false: a new workspace is an empty shell right away.
# new_workspace_picker = true

# Draw borders around split panes.
# "auto" draws them only for split panes, "always" also frames a lone pane
# (only while pane_outer_borders is enabled), "off" disables them.
# Legacy booleans still parse: true = "auto", false = "off".
# pane_borders = "auto"

# Draw borders along the outside edge of the pane area.
# Disable for tmux-style internal splitters without an outside frame.
# pane_outer_borders = true

# Draw interactive scrollbars beside terminal panes.
# Set false to reclaim the scrollbar column and keep it out of terminal-native selections.
# pane_scrollbars = true

# Keep split panes visually separated instead of sharing divider borders.
# pane_gaps = true

# Show detected/reported agent labels in split pane borders when no manual pane name is set.
# show_agent_labels_on_pane_borders = true

# Hide the tab row when a workspace has exactly one tab.
# New tabs can still be created with the configured keybinding.
# hide_tab_bar_when_single_tab = false
# show the bottom hint bar (mode, key hints, agent summary, version)
# hint_bar = true

# Desktop tab row placement: "top" or "bottom".
# tab_bar_position = "top"

# Ordered status entries at the right edge of the desktop tab bar.
# Supported types: zoom, hostname, datetime, text, and command.
# Hostname, datetime, and command entries resolve on the Candi server.
# tab_bar_right = []
# tab_bar_right_separator = " "

# Title Candi writes to the terminal it runs in, which is what window managers
# show in title, tab, and group bars. Tokens are {hostname}, {workspace}, {tab},
# {pane}, and {terminal_title}; {{ and }} are literal braces.
# The title renders on the Candi server, so {hostname} names the host the panes
# run on even when attaching from a remote client.
# Set to "" to leave the outer terminal title alone.
# window_title = "{hostname}: {workspace}"

# Agent panel ordering: "spaces" (grouped by space) or "priority" (attention queue).
# "workspaces" is accepted as an alias for "spaces".
# agent_panel_sort = "spaces"

# Agent status indicators: "dots" preserves the compact color marks; "symbols" uses
# distinct static glyphs for blocked, working, done, idle, and unknown states.
# status_indicators = "dots"

# Agent status badge on each tab label (working ●, needs attention !, idle ○, done ✓).
# tab_badges = true

# Accent color for highlights, borders, and navigation UI.
# Accepts: hex (#89b4fa), named colors (cyan, blue, magenta), or rgb(r,g,b)
# accent = "cyan"

# Expanded agent rows. Built-ins are state_icon, state_text, machine, workspace, tab,
# pane, pane_or_location (pane title, else machine · workspace · tab), agent,
# terminal_title, and terminal_title_stripped.
# Custom values reported through pane metadata use a $name token.
# A token occurrence may be styled with { token = "workspace", fg = "#89b4fa", bold = true, dim = false }.
# Omitted style fields preserve the contextual default.
# [ui.sidebar.agents]
# Blank rows between agent entries. Set to 1 to restore the previous spacing.
# row_gap = 0
# rows = [["state_icon", "agent"], ["pane_or_location"]]
# Optional canonical agent IDs replace the default rows for matching agents.
# [ui.sidebar.agents.rows_by_agent]
# claude = [["state_icon", "machine", "workspace", "tab"], ["terminal_title_stripped"], ["agent"]]

# Expanded space rows. Built-ins are state_icon, state_text, workspace, branch, and git_status.
# Custom values reported through workspace metadata use a $name token, for example $jj_status.
# Inline token styles accept strict #RGB/#RRGGBB foregrounds plus bold and dim booleans.
# [ui.sidebar.spaces]
# Blank rows between space entries. Set to 1 to restore the previous spacing.
# row_gap = 0
# rows = [["state_icon", "workspace"], ["branch", "git_status"]]

# Background notification popup delivery
[ui.toast]
# off = disable pop-up notifications
# candi = show in-app toasts
# terminal = ask the outer terminal to show a desktop notification
# system = ask the OS notification service directly
# delivery = "off"
# delay_seconds = 1

[ui.toast.candi]
# position = "bottom-right"

[ui.toast.clipboard]
# enabled = true
# position = "bottom-center"

# Play sounds when agents change state in background workspaces
[ui.sound]
# enabled = true
# Optional custom mp3 sound files. Relative paths are resolved from this config file's directory.
# path = "sounds/notification.mp3"   # one mp3 file for all sound notifications
# done_path = "sounds/done.mp3"      # overrides only finished notifications
# request_path = "sounds/request.mp3" # overrides only needs-attention notifications

# Per-agent overrides: default | on | off
# By default, droid is muted.
# [ui.sound.agents]
# droid = "off"

[session]
# Resume supported AI-agent panes into their native conversation sessions after
# a Candi server restart. Requires official integrations that report session refs.
# resume_agents_on_restore = true
# Milliseconds between automatic agent restores; 0 starts them without spacing.
# startup_per_agent_delay_ms = 100
# Opening a session whose server runs an older build upgrades it in place with a
# live handoff (panes keep running). false keeps the old server and prints how to
# restart it. `--no-upgrade` (or CANDI_NO_UPGRADE=1) skips it for one attach.
# auto_upgrade = true

[remote]
# Whether candi manages the ssh config used for `candi --remote`.
# When true (default), candi runs remote ssh through a generated config that
# includes your ~/.ssh/config first and adds ServerAliveInterval/
# ServerAliveCountMax as fallbacks (so any keepalive values you set yourself
# still win) to survive idle network/NAT timeouts. Candi also uses a private
# per-attach OpenSSH control socket to reuse the first authenticated connection.
# Set false to run plain ssh against your ssh config unchanged — this does not
# force keepalive or multiplexing off, it only stops candi from adding its own.
# manage_ssh_config = true
# Forward your local ssh-agent to the host. Off by default: candi passes
# -o ForwardAgent=no and -o ForwardX11=no even when ~/.ssh/config forwards
# them, so programs on the host cannot use your keys. `--forward-agent` turns
# it on for one attach.
# forward_agent = false

[clipboard]
# What happens when a program in a pane sets your clipboard with OSC 52.
# "allow" writes it, "ask" shows a y/n prompt with a preview, "off" drops it.
# `--clipboard allow|ask|off` overrides both for one attach.
# local = "allow"
# remote = "ask"

[open]
# What happens when a program in a pane opens a link (`jonggrang open`,
# $BROWSER). "allow" opens it in this machine's browser, "ask" shows a y/n
# prompt with the full URL, "off" drops it. Only http(s) URLs are sent.
# `--open allow|ask|off` overrides both for one attach.
# local = "allow"
# remote = "ask"

[experimental]
# Allow launching candi from inside a candi-managed pane.
# allow_nested = false
# Save recent pane screen history across full server restarts.
pane_history = false
# While prefix mode is active, temporarily switch the host input source to
# an ASCII-capable mode so prefix commands register even when an IME is
# active, then restore the previous input source when prefix mode exits. On
# macOS this selects the ASCII-capable keyboard layout; on Windows it toggles
# a Korean IME between Hangul and English (other IME languages are left
# unchanged). macOS and Windows only; best-effort. Default: false.
# switch_ascii_input_source_in_prefix = false
# Expose the focused pane's cursor to the outer terminal so macOS input
# methods keep tracking the candidate window when TUIs paint their own
# cursor (Claude Code, pi, codex). Trade-off: extra cursor visible for
# apps that hide it without painting a replacement (vim normal mode, etc.).
# reveal_hidden_cursor_for_cjk_ime = false
# Optional allow-list: only reveal for focused panes whose detected agent
# matches one of these names. Empty means apply to any focused pane.
# If the list contains no valid names, the reveal does not apply.
# Accepted: pi, claude, codex, gemini, cursor, devin, cline, opencode,
# copilot, kimi, kiro, droid, amp, grok, hermes, kilo, qodercli, qoder, qwen,
# qwen-code, letta, letta-code, maki.
# cjk_ime_agents = []
# Cursor shape rendered when reveal_hidden_cursor_for_cjk_ime is true.
# Values: block, steady_block (default), underline, steady_underline, bar, steady_bar.
# cjk_ime_cursor_shape = "steady_block"

[advanced]
# Maximum scrollback buffer size in bytes retained per pane terminal.
# Matches Ghostty's default scrollback-limit behavior.
# scrollback_limit_bytes = 10000000
"##;

// Bundled at build time so the printed skill always matches this binary's release.
const SKILL: &str = include_str!("../skills/candi/SKILL.md");

fn should_block_nested(config: &config::Config) -> bool {
    should_block_nested_for_env(config, std::env::var(CANDI_ENV_VAR).ok().as_deref())
}

fn should_block_nested_for_env(config: &config::Config, candi_env: Option<&str>) -> bool {
    !config.experimental.allow_nested && candi_env == Some(CANDI_ENV_VALUE)
}

fn random_nested_message() -> &'static str {
    use std::time::{SystemTime, UNIX_EPOCH};

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.subsec_nanos() as usize)
        .unwrap_or(0);
    let index = (nanos ^ (std::process::id() as usize)) % NESTED_CANDI_MESSAGES.len();
    NESTED_CANDI_MESSAGES[index]
}

fn exit_if_nested_disabled(config: &config::Config) {
    if should_block_nested(config) {
        eprintln!("\x1b[1merror:\x1b[0m nested candi is disabled by default.");
        eprintln!("see configuration if you want to enable it.");
        eprintln!();
        eprintln!("\x1b[2m\"{}\"\x1b[0m", random_nested_message());
        std::process::exit(1);
    }
}

fn args_as_utf8<I>(args: I) -> Result<Vec<String>, String>
where
    I: IntoIterator<Item = std::ffi::OsString>,
{
    args.into_iter()
        .enumerate()
        .map(|(index, arg)| {
            arg.into_string()
                .map_err(|_| format!("argument {index} is not valid UTF-8"))
        })
        .collect()
}

fn finish_cli(outcome: io::Result<cli::CommandOutcome>) -> io::Result<()> {
    match outcome {
        Ok(cli::CommandOutcome::Handled(code)) => std::process::exit(code),
        Ok(cli::CommandOutcome::NotCli) => Ok(()),
        Err(err) if cli::protocol_mismatch_was_reported(&err) => std::process::exit(1),
        Err(err) if cli::server_not_running_was_reported(&err) => {
            if let Some(response) = cli::server_not_running_reported_response(&err) {
                if let Ok(json) = serde_json::to_string(response) {
                    eprintln!("{json}");
                }
            }
            std::process::exit(1);
        }
        Err(err) => Err(err),
    }
}

/// candi is a fork of herdr and must never talk to a running herdr. Drop every
/// inherited upstream `HERDR_*` variable before anything else runs, so neither
/// candi nor any process it spawns (panes, plugins, hooks) can pick up an outer
/// herdr's socket path or pane identity.
fn scrub_upstream_herdr_env() {
    let keys: Vec<_> = std::env::vars_os()
        .map(|(key, _)| key)
        .filter(|key| key.to_string_lossy().starts_with("HERDR_"))
        .collect();
    for key in keys {
        // SAFETY: called first thing in `main`, before any thread is spawned.
        #[allow(unused_unsafe)]
        unsafe {
            std::env::remove_var(key);
        }
    }
}

static PROCESS_ARGS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
static LAUNCH_PREFIX: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

/// The argument vector candi was started with (`argv[0]` first). In a
/// multi-call host (jonggrang) this is what the host passed to [`run`], not
/// the host's own `std::env::args()`.
pub(crate) fn process_args() -> Vec<String> {
    PROCESS_ARGS
        .get()
        .cloned()
        .unwrap_or_else(|| std::env::args().collect())
}

/// Arguments that select candi when candi is embedded in a host binary
/// (jonggrang: `["runtime"]`). Every self-exec (server daemon, live handoff,
/// client) puts them before candi's own arguments, and they are exported to
/// panes, hooks, plugins and custom commands as `CANDI_BIN_ARGS`
/// (space-separated) next to `CANDI_BIN_PATH`. Call before [`run`].
pub fn set_launch_prefix(args: Vec<String>) {
    let _ = LAUNCH_PREFIX.set(args);
}

static FOLLOW_SIZE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Make this process's client a size follower: it never takes a tab's
/// geometry (pane sizes) while another client without this mode views the
/// tab, so its input, focus and window size do not resize the panes (and so
/// do not make every harness in the tab repaint). Alone on a tab it still
/// sizes it. `jonggrang attach --follow-size`. Call before [`run`].
pub fn set_follow_size(follow: bool) {
    FOLLOW_SIZE.store(follow, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn follow_size() -> bool {
    FOLLOW_SIZE.load(std::sync::atomic::Ordering::Relaxed)
}

pub use protocol::open_url::{OpenRequest as OpenUrlRequest, OpenResult as OpenUrlResult};

/// Ask the candi server this process runs under (the pane's
/// `CANDI_SOCKET_PATH`) to open `request.url` on its most recently active
/// attached client (`jonggrang open`). `delivered: false` with `no_client`
/// means nobody is attached; an `Err` means no candi server answered.
pub fn request_open_url(request: &OpenUrlRequest) -> io::Result<OpenUrlResult> {
    client::open_url::send_open_request(&server::socket_paths::client_socket_path(), request)
}

/// Extra env vars for the local client process of `--remote` attaches
/// (jonggrang passes its local MCP confirm socket). Call before [`run`].
pub fn set_remote_client_env(vars: Vec<(String, String)>) {
    remote::set_remote_client_env(vars);
}

/// Cleanup to run before an `attach --remote` ended by SIGINT, SIGTERM or
/// SIGHUP exits with 128+signal (jonggrang: drop its local MCP forwarding).
/// From this call on the process catches those signals; with no client
/// running, a signal runs `hook` and then has its default effect.
pub fn set_remote_termination_hook(hook: fn()) {
    remote::set_termination_hook(hook);
}

/// See [`set_launch_prefix`]; empty for the standalone `candi` binary.
pub(crate) fn launch_prefix() -> &'static [String] {
    LAUNCH_PREFIX.get().map(Vec::as_slice).unwrap_or(&[])
}

/// Set `CANDI_BIN_PATH` (and `CANDI_BIN_ARGS` when embedded) for a child.
pub(crate) fn bin_env() -> Vec<(String, String)> {
    let mut env = Vec::new();
    if let Ok(exe) = crate::platform::launch_executable() {
        env.push(("CANDI_BIN_PATH".to_string(), exe.display().to_string()));
        if !launch_prefix().is_empty() {
            env.push(("CANDI_BIN_ARGS".to_string(), launch_prefix().join(" ")));
        }
    }
    env
}

/// `session list --json` run on the SSH `target` by the remote binary that
/// `--remote` attach would use (same SSH setup and binary discovery). Errors
/// when the host has no binary yet or it cannot list (an old one).
pub fn remote_session_list_json(target: &str) -> io::Result<String> {
    if let Some(program) = remote::tunnel_program() {
        return remote::tunnel_session_list_json(program, target);
    }
    remote::SavedSshSetup::connect(target)?.session_list_json()
}

/// `--remote` over jonggrang's tunnel: run `program` (argv, an
/// ssh-compatible program: `jonggrang tunnel ssh-shim`) wherever the attach
/// would run `ssh`, and skip what only an ssh host needs (platform
/// detection, binary discovery and seeding). Call before [`run`].
pub fn set_remote_tunnel_program(program: Vec<String>) {
    remote::set_tunnel_program(program);
}

/// candi's UI themes, for embedders that draw their own screens in the same
/// colours (jonggrang's board and viewer).
pub mod theme {
    pub use crate::config::{
        builtin_theme_tokens, canonical_theme, configured_theme_tokens, theme_tokens_from_file,
        ThemeColor, ThemeTokens, THEME_NAMES,
    };
}

/// candi's config file (`CANDI_CONFIG_PATH`, else `config.toml` in the
/// config dir); jonggrang reads its `[board.keys]` and `[viewer.keys]` there.
pub fn config_path() -> std::path::PathBuf {
    crate::config::config_path()
}

static HOST_VERSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The release version of the program candi is embedded in (jonggrang's
/// `0.31.0`). `status client --json` reports it as `host_version`, and
/// `--remote` attach compares it with the host's to warn about a mismatch
/// (candi's own version is the same on both sides). Call before [`run`].
pub fn set_host_version(version: &str) {
    let _ = HOST_VERSION.set(version.to_owned());
}

/// See [`set_host_version`]; `None` for the standalone `candi` binary.
pub(crate) fn host_version() -> Option<&'static str> {
    HOST_VERSION.get().map(String::as_str)
}

/// candi's version string, e.g. `0.9.5`.
pub fn version() -> String {
    crate::build_info::version()
}

/// Run candi exactly as its own `main` does, with `args` as the full argument
/// vector (`argv[0]` first). Most commands exit the process themselves.
pub fn run(args: Vec<std::ffi::OsString>) -> io::Result<()> {
    scrub_upstream_herdr_env();
    let raw_args: Vec<String> = match args_as_utf8(args) {
        Ok(args) => args,
        Err(err) => {
            eprintln!("error: {err}");
            eprintln!("run 'jonggrang runtime --help' for usage");
            std::process::exit(2);
        }
    };
    let _ = PROCESS_ARGS.set(raw_args.clone());
    #[cfg(windows)]
    if let Some(result) = platform::maybe_activate_desktop_notification(&raw_args) {
        return result;
    }
    if let Some(outcome) = cli::maybe_run_machine(&raw_args) {
        return finish_cli(outcome);
    }
    let args = match session::configure_from_args(&raw_args) {
        Ok(args) => args,
        Err(err) => {
            eprintln!("error: {err}");
            eprintln!("run 'jonggrang runtime --help' for usage");
            std::process::exit(2);
        }
    };
    let (args, remote_launch) = match remote::extract_remote_args(&args) {
        Ok(parsed) => parsed,
        Err(err) => {
            eprintln!("error: {err}");
            eprintln!("run 'jonggrang runtime --help' for usage");
            std::process::exit(2);
        }
    };
    let args = strip_no_upgrade(args);

    if remote_launch.is_some()
        && args.get(1).is_some()
        && !args.iter().any(|a| {
            matches!(
                a.as_str(),
                "--help" | "-h" | "--version" | "-V" | "--default-config" | "--skill"
            )
        })
    {
        eprintln!("error: --remote can only be used with the default launch command");
        eprintln!("run 'jonggrang runtime --help' for usage");
        std::process::exit(2);
    }

    finish_cli(cli::maybe_run(&args))?;

    if args.get(1).map(String::as_str) == Some("remote-api-bridge") {
        return remote::run_remote_api_bridge(&args[2..]);
    }

    // Subcommands and flags (no TUI, no logging needed)
    if args.get(1).map(|s| s.as_str()) == Some("remote-client-bridge") {
        return remote::run_remote_client_bridge(&args[2..]);
    }

    if args.get(1).map(|s| s.as_str()) == Some("server") {
        return server::headless::run_server();
    }

    // Hidden client mode: connect to an existing server's client socket.
    if args.get(1).map(|s| s.as_str()) == Some("client") {
        let loaded_config = config::Config::load();
        exit_if_nested_disabled(&loaded_config.config);
        return client::run_client();
    }

    if args.iter().any(|a| a == "--help" || a == "-h") {
        platform::begin_cli_output();
        println!("candi — terminal workspace manager for AI coding agents");
        println!();
        println!("Usage: jonggrang runtime [options]");
        println!("       jonggrang runtime --session <name> [options]");
        println!("       jonggrang runtime --machine <label-or-id> <command>");
        println!("       jonggrang runtime --remote <ssh-target> [--session <name>]");
        println!("       jonggrang runtime session attach <name>");
        println!("       jonggrang runtime completion zsh");
        println!("       jonggrang runtime machine <subcommand> ...");
        println!("       jonggrang runtime server stop");
        println!("       jonggrang runtime server reload-config");
        println!("       jonggrang runtime api <subcommand> ...");
        println!("       jonggrang runtime completion <shell>");
        println!("       jonggrang runtime config <subcommand> ...");
        println!("       jonggrang runtime workspace <subcommand> ...");
        println!("       jonggrang runtime worktree <subcommand> ...");
        println!("       jonggrang runtime tab <subcommand> ...");
        println!("       jonggrang runtime notification <subcommand> ...");
        println!("       jonggrang runtime agent <subcommand> ...");
        println!("       jonggrang runtime pane <subcommand> ...");
        println!("       jonggrang runtime session <subcommand> ...");
        println!("       jonggrang runtime integration <subcommand> ...");
        println!();
        println!("Common commands:");
        for (command, description) in [
            ("candi", "Launch or attach to the persistent session"),
            (
                "jonggrang runtime status [server|client]",
                "Show local client and running server status",
            ),
            (
                "jonggrang runtime completion zsh",
                "Generate shell completions for zsh",
            ),
            (
                "jonggrang runtime server stop",
                "Stop the running server via the API socket",
            ),
            (
                "jonggrang runtime server reload-config",
                "Reload config.toml in the running server",
            ),
            (
                "jonggrang runtime config reset-keys",
                "Back up config.toml and remove custom keybindings",
            ),
            (
                "jonggrang runtime machine <subcommand>",
                "Manage saved SSH machines",
            ),
            (
                "jonggrang runtime api <subcommand>",
                "Inspect socket API metadata and live runtime state",
            ),
            (
                "jonggrang runtime workspace <subcommand>",
                "Workspace helpers over the socket API",
            ),
            (
                "jonggrang runtime worktree <subcommand>",
                "Git worktree helpers over the socket API",
            ),
            (
                "jonggrang runtime tab <subcommand>",
                "Tab helpers over the socket API",
            ),
            (
                "jonggrang runtime notification <subcommand>",
                "Notification helpers over the socket API",
            ),
            (
                "jonggrang runtime agent <subcommand>",
                "Agent/terminal helpers over the socket API",
            ),
            (
                "jonggrang runtime pane <subcommand>",
                "Pane control helpers over the socket API",
            ),
            (
                "jonggrang runtime session <subcommand>",
                "Manage named persistent sessions",
            ),
            (
                "jonggrang runtime integration <subcommand>",
                "Manage built-in agent integrations",
            ),
        ] {
            println!("  {command:<32} {description}");
        }
        println!();
        println!("Advanced commands:");
        println!(
            "  {:<32} Run as headless server",
            "jonggrang runtime server"
        );
        println!();
        println!("Options:");
        println!("  --session <name>    Use or create a named persistent session");
        println!("  --machine <label-or-id>  Run an API command on a saved SSH machine");
        println!("  --remote <target>   Attach through SSH to a remote Candi server");
        println!("  --remote-keybindings <local|server>");
        println!("                      Keybindings for --remote app attach (default: local)");
        println!("  --handoff           Live handoff for remote attach (default when supported)");
        println!("  --no-upgrade        Attach without upgrading an older session server in place");
        println!("  --default-config    Print default configuration and exit");
        println!("  --skill             Print the agent skill file and exit");
        println!("  --version, -V       Print version and exit");
        println!("  --help, -h          Show this help");
        println!();
        println!("Config: {}", config::config_path().display());
        println!("Logs:   {}", logging::help_log_paths_summary());
        println!("Env:    CANDI_CONFIG_PATH overrides config file path");
        println!("Home:   Jonggrang runtime (fork of herdr; see NOTICE)");
        println!();
        println!("{}", cli::AGENT_HELP_FOOTER);
        return Ok(());
    }

    if args.iter().any(|a| a == "--version" || a == "-V") {
        platform::begin_cli_output();
        println!("candi {}", crate::build_info::version());
        return Ok(());
    }

    if args.iter().any(|a| a == "--default-config") {
        platform::begin_cli_output();
        print!("{DEFAULT_CONFIG}");
        return Ok(());
    }

    if args.iter().any(|a| a == "--skill") {
        platform::begin_cli_output();
        print!("{SKILL}");
        return Ok(());
    }

    // Reject unknown flags
    let known_flags = [
        "--session",
        "--machine",
        "--remote",
        "--remote-keybindings",
        "--version",
        "-V",
        "--default-config",
        "--skill",
        "--help",
        "-h",
    ];
    for arg in &args[1..] {
        let arg_name = arg.split_once('=').map(|(name, _)| name).unwrap_or(arg);
        if arg.starts_with('-') && !known_flags.contains(&arg_name) {
            eprintln!("unknown option: {arg}");
            eprintln!("run 'jonggrang runtime --help' for usage");
            std::process::exit(2);
        }
        if !arg.starts_with('-')
            && ![
                "server",
                "client",
                "remote-client-bridge",
                "status",
                "config",
                "machine",
                "workspace",
                "worktree",
                "pane",
                "session",
                "integration",
            ]
            .contains(&arg.as_str())
        {
            eprintln!("unknown command: {arg}");
            eprintln!("run 'jonggrang runtime --help' for usage");
            std::process::exit(2);
        }
    }

    if let Some(remote_launch) = remote_launch {
        let remote_target = remote_launch.target.clone();
        if let Err(err) = remote::run_remote(remote_launch) {
            eprintln!("error: {err}");
            remote::print_remote_error_hint(&err, &remote_target);
            std::process::exit(1);
        }
        return Ok(());
    }

    let loaded_config = config::Config::load();
    exit_if_nested_disabled(&loaded_config.config);

    let saved_federation =
        client::endpoint::EndpointCatalog::load().is_ok_and(|catalog| catalog.has_enabled_ssh());
    if let Err(err) = server::autodetect::auto_detect_launch(saved_federation) {
        eprintln!("candi: {err}");
        std::process::exit(1);
    }
    Ok(())
}

/// `--no-upgrade` on the default launch command (attach): attach without
/// upgrading an older session server in place. Removed from `args`.
fn strip_no_upgrade(args: Vec<String>) -> Vec<String> {
    let default_launch = args.iter().skip(1).all(|arg| arg.starts_with('-'));
    if !default_launch || !args.iter().skip(1).any(|arg| arg == "--no-upgrade") {
        return args;
    }
    server::upgrade::request_no_upgrade();
    args.into_iter()
        .enumerate()
        .filter(|(index, arg)| *index == 0 || arg != "--no-upgrade")
        .map(|(_, arg)| arg)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_upgrade_is_removed_from_the_default_launch_only() {
        let strs = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            strip_no_upgrade(strs(&["candi", "--no-upgrade"])),
            strs(&["candi"])
        );
        // A subcommand keeps its own arguments.
        assert_eq!(
            strip_no_upgrade(strs(&["candi", "pane", "--no-upgrade"])),
            strs(&["candi", "pane", "--no-upgrade"])
        );
    }

    #[test]
    fn default_config_lists_ui_accent_before_nested_tables() {
        let accent_marker = "# accent = \"cyan\"";
        assert_eq!(DEFAULT_CONFIG.matches(accent_marker).count(), 1);

        let accent = DEFAULT_CONFIG.find(accent_marker).unwrap();
        let sidebar = DEFAULT_CONFIG.find("# [ui.sidebar.agents]").unwrap();

        assert!(accent < sidebar);
    }

    #[test]
    fn nested_candi_blocks_when_env_is_set() {
        let config = config::Config::default();
        assert!(should_block_nested_for_env(&config, Some(CANDI_ENV_VALUE)));
    }

    #[test]
    fn nested_candi_does_not_block_when_allowed() {
        let config: config::Config =
            toml::from_str("[experimental]\nallow_nested = true\n").unwrap();
        assert!(!should_block_nested_for_env(&config, Some(CANDI_ENV_VALUE)));
    }

    #[test]
    fn nested_candi_does_not_block_without_env() {
        let config = config::Config::default();
        assert!(!should_block_nested_for_env(&config, None));
    }

    #[test]
    fn random_nested_message_comes_from_known_set() {
        let message = random_nested_message();
        assert!(NESTED_CANDI_MESSAGES.contains(&message));
    }

    #[test]
    fn nested_message_strings_no_longer_repeat_candi_prefix() {
        assert!(NESTED_CANDI_MESSAGES
            .iter()
            .all(|message| !message.starts_with("candi:")));
    }

    #[cfg(unix)]
    fn invalid_utf8_arg() -> std::ffi::OsString {
        use std::os::unix::ffi::OsStringExt;
        std::ffi::OsString::from_vec(vec![0xff])
    }

    #[cfg(windows)]
    fn invalid_utf8_arg() -> std::ffi::OsString {
        use std::os::windows::ffi::OsStringExt;
        std::ffi::OsString::from_wide(&[0xd800])
    }

    #[test]
    fn args_as_utf8_passes_through_valid_arguments() {
        let args = ["candi", "pane", "get", "pane-1"].map(std::ffi::OsString::from);
        assert_eq!(
            args_as_utf8(args).unwrap(),
            ["candi", "pane", "get", "pane-1"]
        );
    }

    #[test]
    fn args_as_utf8_reports_the_offending_argument_instead_of_panicking() {
        let args = vec![
            std::ffi::OsString::from("candi"),
            std::ffi::OsString::from("pane"),
            invalid_utf8_arg(),
        ];
        assert_eq!(
            args_as_utf8(args).unwrap_err(),
            "argument 2 is not valid UTF-8"
        );
    }
}
