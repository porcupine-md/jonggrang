# Themes

candi, the terminal workspace inside jonggrang, draws its sidebar, tabs and
borders in a theme you pick in its config. jonggrang builds one shared colour
palette from that same theme, for its own screens (the board and the file
viewer).

> **Status:** the shared palette exists, but the board and the viewer do not
> use it yet. They still draw in fixed ANSI colours, and the viewer still
> highlights code with `base16-ocean`. Later releases move them onto the
> palette; this page will say so when they do.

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
review, dark gray for muted text and borders.

## For developers

The palette lives in `jg_proto::palette`:

- `Palette`: the roles above, with `Colour` values (`Reset`, `Indexed(n)`,
  `Rgb`).
- `palette::active()`: the process-wide palette, resolved once
  (`JONGGRANG_THEME`, else candi's config). `palette::set_active` fixes it
  first, for a preview.
- `palette::builtin(name)`, `palette::theme_names()`,
  `palette::from_config_file(path, light)`.

jg-proto's `candi` feature (on in the `jonggrang` binary) builds palettes from
`candi::theme`, which exports candi's theme tokens and config resolution.
Without the feature, for crates that do not link candi, every palette is the
`terminal` one.
