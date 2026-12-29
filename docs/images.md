# Images in panes

Apps in candi panes can draw images with the kitty graphics protocol. Pi's
image previews are one example; any kitty-capable TUI works the same way.
candi's pane terminal takes the images and passes them on to every attached
client whose own terminal can show them.

## Which terminals show images

Each client checks its own terminal when it attaches. Several clients can
attach to one session from different terminals, over SSH or the
[tunnel](tunnel.md), so each one is checked on its own.

1. **Probe.** The client sends a kitty graphics query (`a=q`: the terminal
   checks a 1x1 image but never stores or shows it), then a DA1 request. A
   reply to the query means kitty graphics. A DA1 reply with nothing before
   it means no kitty graphics. DA1 attribute 4 means sixel.
2. **Environment.** When the terminal does not answer within 250 ms (or on
   Windows), candi reads the variables the outer terminal sets:
   `KITTY_WINDOW_ID`, `TERM_PROGRAM` (`kitty`, `ghostty`, `WezTerm`,
   `iTerm.app`), `TERM` (`xterm-kitty`, `xterm-ghostty`),
   `GHOSTTY_RESOURCES_DIR`, `WEZTERM_PANE`, `ITERM_SESSION_ID`, `LC_TERMINAL`.

| Result | Images |
|---|---|
| `kitty` (kitty, Ghostty, WezTerm with kitty graphics on, a candi pane) | shown |
| `iterm2` | not supported yet: images stay off |
| `sixel` | not supported yet: images stay off |
| `none` | off |

candi never writes graphics escapes to a client whose terminal is not
`kitty`, so they cannot show up as garbage text. Inside tmux or screen the
outer multiplexer swallows the query, so the result is `none`.

## Config

In candi's `config.toml` (`[terminal]`):

```toml
[terminal]
# "auto" (default): images for terminals that pass the check above.
# true: always send images, no probe. false: never; panes are not told.
kitty_graphics = "auto"
```

`[experimental] kitty_graphics` is the old name for this key and still works
(`true` or `false`). A change needs a candi restart.

## What pane apps see

When `kitty_graphics` is not `false`, every new pane gets:

| Variable | Value | For |
|---|---|---|
| `CANDI_IMAGE_PROTOCOL` | `kitty` | any app: candi's pane terminal accepts kitty graphics |
| `PI_IMAGE_PROTOCOL` | `kitty` | Pi, which reads its image support from the environment and does not know `TERM_PROGRAM=candi`. A value you set yourself is kept |

candi keeps `TERM_PROGRAM=candi` and does not pass on host handles such as
`KITTY_WINDOW_ID`. The variables say what the pane terminal accepts, not
what each client shows: an app draws its image once, and a client on a
terminal without images shows the space it takes up as blank.

Claude Code does not draw images inline (it shows `[Image #N]`), so this does
not apply to it.

## Checking

`jonggrang doctor` prints a `graphics` line for the terminal it runs in, for
example `kitty (detected)`, `none (detected; images off)` or
`iterm2 (from environment; not supported yet, images off)`. With `--json` or
`--report` it reads the environment only and does not probe. candi's client
log records the same line (`outer terminal graphics`) for every attach.
