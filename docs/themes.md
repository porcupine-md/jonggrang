# Themes

candi, the terminal workspace inside jonggrang, draws its sidebar, tabs and
borders in a theme you pick in its config. jonggrang builds one shared colour
palette from that same theme for its own screens: the board (`jonggrang
board`, and the text board of `jonggrang status`) and the file viewer
(`jonggrang files`). Switch the candi theme and they follow it the next time
they start.

## Pick a theme

Set the theme in candi's config file, `~/.config/candi/config.toml`
(`$XDG_CONFIG_HOME/candi/config.toml`; `$CANDI_CONFIG_PATH` overrides the
path):

```toml
[theme]
name = "tokyo-night"
```

Built-in themes: `catppuccin` (the default), `catppuccin-latte`, `terminal`,
`tokyo-night`, `tokyo-night-day`, `dracula`, `nord`, `gruvbox`,
`gruvbox-light`, `one-dark`, `one-light`, `solarized`, `solarized-light`,
`kanagawa`, `kanagawa-lotus`, `rose-pine`, `rose-pine-dawn`, `vesper`. candi's
aliases work too (`catppuccin-mocha`, `tokyonight`, `gruvbox-dark`, `dawn`,
…).

The palette follows candi's rules:

- `[theme] name` picks the theme.
- With `auto_switch = true`, `dark_name` or `light_name` is used instead.
  jonggrang decides light or dark from `COLORFGBG` (a background of 7 or 15
  is light); when it cannot tell, it uses dark, as candi does.
- `[theme.custom]` overrides, and `[theme.custom.dark]` /
  `[theme.custom.light]` with `auto_switch`, apply on top.

Nothing is required. A missing or empty config file, no `[theme]` section,
an unknown theme name or a broken file all give the default, `catppuccin`,
never an error. A broken section elsewhere in the file does not stop
`[theme]` from being read.

### Preview a theme: `JONGGRANG_THEME`

`JONGGRANG_THEME=<name>` picks a built-in theme for jonggrang's own screens,
over candi's config. An unknown name is ignored. Custom overrides do not
apply to it. candi itself does not read it.

## Palette roles

Screens ask for colours by role, never by hue:

| Role | Used for |
|---|---|
| `crust`, `mantle`, `base` | backgrounds, deepest to main |
| `surface0`, `surface1` | raised surfaces: selected, focused, hovered |
| `text`, `subtext`, `muted` | body, secondary and dim text |
| `accent`, `accent2` | titles, keys, focus; a second accent |
| `selection` | the selected row or text |
| `border`, `border_focus` | borders, and the focused border |
| `ok` | done, passed (green) |
| `info` | working, info (blue or mint) |
| `warn` | waiting, warning (amber) |
| `error` | blocked, failed (red or coral) |
| `review` | review, approval (mauve) |
| `diff_add_bg`, `diff_remove_bg` | added and removed diff lines |
| `dark` | a dark background: pick a dark syntax-highlight theme |

The colours come from candi's own theme definitions, so a theme looks the
same in candi and in jonggrang. Two adjustments keep every theme readable:

- **Text contrast.** `text` gets at least 4.5:1 contrast (WCAG AA) on `base`
  and `mantle`. A theme that ships less (`solarized-light`,
  `tokyo-night-day`) has its text darkened (light themes) or lightened (dark
  themes) just enough.
- **Distinct status hues.** When two status roles would get nearly the same
  colour (in `vesper`, mauve and peach are almost equal), the later role
  takes its next candidate (for `review`: teal).

The `terminal` theme maps the roles to the 16 ANSI colours, so screens keep
the terminal's own background and look as they did before themes: green for
ok, cyan for info and accent, yellow for warn, red for error, magenta for
review and agent names (`accent2`), dark gray for muted text and borders,
and the 256-colour gray 236 behind the board's selected row.

## The board

`jonggrang board` and the text board of `jonggrang status` (with `--watch`
too) draw every colour from the palette:

| What | Role |
|---|---|
| screen background, body text | `base`, `text` (the TUI; the text board keeps the terminal's background) |
| section headings, the `JONGGRANG` badge | `accent` (headings bold, rules in `border` or `muted`) |
| progress bar | `accent`, `ok` once every task is finished |
| done | `ok` |
| running, claimed, working agents | `info` |
| waiting, waits lease, context use from 60% | `warn` |
| blocked, review (failed gate), deadlock, stuck agents | `error` |
| approval and its review lanes | `review` |
| ready | `accent` |
| agent names, lease holders | `accent2` |
| ids, ages, roles and other dim text, queued, cancelled | `muted` (plain faint text on `terminal`) |
| selected row | `selection` |
| popups (help, prompts) | `mantle` background, rounded `border_focus` border |
| harness names | their own hue in the theme's shade (`info`, `review`, `accent2`, `ok`, `warn`) |

Status glyphs (`✔ ◐ ● ◔ ◇ ✖ ○ ⊘`) take their status colour. The same role
colours apply to task statuses in `jonggrang task list`, agent statuses and
context meters in `jonggrang link list`, and the agent table `jonggrang up` prints.
Output to a pipe, `--json` and `NO_COLOR` stay uncoloured, as before.

## The file viewer

`jonggrang files` (the tree, the code and markdown views, Uncommitted,
Git, Changes, Issues, and the help and finder popups) draws every colour from
the palette. The diff page the board opens is drawn the same way:

| What | Role |
|---|---|
| screen background, body text | `base`, `text` |
| current header tab | `accent` background |
| inactive tabs' labels, separators, line numbers | `muted` |
| hint bar | keys in `accent`, labels in `subtext` |
| selected row (focused pane) | `selection` background, `text` |
| selected row (other pane) | `surface0` background |
| pane separators, popup borders | `border`, `border_focus` |
| popup background | `mantle` |
| added / modified / deleted / untracked | `ok` / `warn` / `error` / `accent2` |
| conflicts, errors | `error` |
| labels, stash, untouched files | `review` |
| directories, links, hunk headers | `info` |
| diff lines | `diff_add_bg`, `diff_remove_bg`; changed words and gutters are stronger tints of `ok` and `error` over `base` |
| search hits, review highlights | `warn` (current hit), tints of `warn` over `base` |
| markdown code blocks | `mantle` background, inline code in `warn` |

Syntax highlighting picks one of syntect's bundled themes to fit the
palette:

| Theme | Syntax theme |
|---|---|
| `terminal` | `base16-ocean.dark` (as before themes) |
| `solarized`, `solarized-light` | `Solarized (dark)`, `Solarized (light)` |
| other dark themes | `base16-eighties.dark` |
| other light themes | `InspiredGitHub` |

Only foreground colours are used. A token colour with less than 3:1 contrast
on the background is moved towards the palette's `text` until it has 3:1.

With the `terminal` theme the viewer keeps the terminal's own background
and draws exactly the colours it drew before themes.

## For developers

The palette lives in `jg_proto::palette`:

- `Palette`: the roles above, with `Colour` values (`Reset`, `Indexed(n)`,
  `Rgb`).
- `palette::active()`: the process-wide palette, resolved once
  (`JONGGRANG_THEME`, else candi's config). `palette::set_active` fixes it
  first, for a preview.
- `palette::builtin(name)`, `palette::theme_names()`,
  `palette::from_config_file(path, light)`.

The board asks `tui::theme` (ratatui, in jg-cli) and `style` (ANSI escape
codes for the text board and other commands: `ok`, `info`, `warn`,
`error`, `review`, `accent`, `accent2`, `muted`, `sgr`) for roles; the
plain hue helpers (`red`, `green` …) stay for output that is not themed.

The viewer maps the palette to ratatui colours once, in
`jg_view::theme` (`theme::t()`). Its own unit tests always use the
`terminal` palette, so snapshots do not depend on your candi config.

jg-proto's `candi` feature (on in the `jonggrang` binary) builds palettes from
`candi::theme`, which exports candi's theme tokens and config resolution.
Without the feature, for crates that do not link candi, every palette is the
`terminal` one.
