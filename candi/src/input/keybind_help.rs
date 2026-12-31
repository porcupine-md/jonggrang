use std::borrow::Cow;

use crossterm::event::{KeyCode, KeyModifiers};

use crate::{
    config::{ActionKeybinds, IndexedKeybind, Keybinds},
    input::TerminalKey,
};

pub(crate) type KeybindHelpEntry = (String, Cow<'static, str>);
pub(crate) type KeybindHelpGroup = (KeybindHelpSection, &'static str, Vec<KeybindHelpEntry>);

/// Top-level split of the cheat-sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeybindHelpSection {
    /// Keys pressed after the prefix; shown without the prefix.
    Prefix,
    /// Keys that work without the prefix.
    Direct,
    /// Keys inside navigate, resize and copy modes, plus mouse gestures.
    Modes,
}

/// The character a key types, for overlay shortcuts and text fields.
pub(crate) fn keybind_help_text_char(key: &TerminalKey) -> Option<char> {
    if !key.modifiers.difference(KeyModifiers::SHIFT).is_empty() {
        return None;
    }
    // Text the host says the key produced is authoritative: kitty hosts may
    // report Shift+/ as `/` with text `?` and no shifted alternate.
    if let Some(text) = key.generated_text.as_deref() {
        let mut chars = text.chars();
        if let (Some(character), None) = (chars.next(), chars.next()) {
            if !character.is_control() {
                return Some(character);
            }
        }
    }
    if let Some(character) = key.shifted_codepoint.and_then(char::from_u32) {
        return Some(character);
    }
    let KeyCode::Char(character) = key.code else {
        return None;
    };
    Some(character)
}

fn entry(key: impl Into<String>, label: &'static str) -> KeybindHelpEntry {
    (key.into(), Cow::Borrowed(label))
}

const PANES: &str = "Panes";
const TABS: &str = "Tabs";
const WORKSPACES: &str = "Workspaces";
const AGENTS: &str = "Agents";
const MISC: &str = "Search & misc";
const GROUP_ORDER: [&str; 6] = [PANES, TABS, WORKSPACES, AGENTS, MISC, "Custom commands"];

/// `shift+x` reads as `X` in the cheat-sheet, like the hint bar.
fn compact_label(label: &str) -> String {
    if let Some(rest) = label.strip_prefix("shift+") {
        let mut chars = rest.chars();
        if let (Some(c), None) = (chars.next(), chars.next()) {
            if c.is_ascii_lowercase() {
                return c.to_ascii_uppercase().to_string();
            }
        }
    }
    label.to_owned()
}

fn prefix_labels(bindings: &ActionKeybinds) -> Vec<String> {
    bindings
        .bindings
        .iter()
        .filter(|binding| binding.trigger.is_prefix())
        .map(|binding| {
            compact_label(
                binding
                    .label
                    .strip_prefix("prefix+")
                    .unwrap_or(&binding.label),
            )
        })
        .collect()
}

fn direct_labels(bindings: &ActionKeybinds) -> Vec<String> {
    bindings
        .bindings
        .iter()
        .filter(|binding| binding.trigger.is_direct())
        .map(|binding| compact_label(&binding.label))
        .collect()
}

fn indexed_labels(bindings: &[IndexedKeybind], prefix: bool) -> Vec<String> {
    let filtered = bindings
        .iter()
        .filter(|binding| binding.trigger.is_prefix() == prefix)
        .map(|binding| IndexedKeybind {
            trigger: binding.trigger,
            label: if prefix {
                binding
                    .label
                    .strip_prefix("prefix+")
                    .unwrap_or(&binding.label)
                    .to_owned()
            } else {
                binding.label.clone()
            },
        })
        .collect::<Vec<_>>();
    let mut parts = Vec::new();
    let mut index = 0;
    while index < filtered.len() {
        if let Some(range_prefix) = indexed_range_prefix(&filtered[index..]) {
            parts.push(format!("{range_prefix}1..9"));
            index += 9;
        } else {
            parts.push(filtered[index].label.clone());
            index += 1;
        }
    }
    parts
}

fn indexed_range_prefix(bindings: &[IndexedKeybind]) -> Option<&str> {
    let run = bindings.get(..9)?;
    let prefix = run[0].label.strip_suffix('1')?;
    for (offset, binding) in run.iter().enumerate() {
        let digit = char::from(b'1' + offset as u8);
        if binding.label.strip_suffix(digit) != Some(prefix) {
            return None;
        }
    }
    Some(prefix)
}

/// Collects prefix and direct entries per group, keeping group order.
#[derive(Default)]
struct HelpBuilder {
    prefix: Vec<(&'static str, Vec<KeybindHelpEntry>)>,
    direct: Vec<(&'static str, Vec<KeybindHelpEntry>)>,
}

impl HelpBuilder {
    fn push(&mut self, prefix: bool, group: &'static str, key: String, label: Cow<'static, str>) {
        let groups = if prefix {
            &mut self.prefix
        } else {
            &mut self.direct
        };
        match groups.iter_mut().find(|(name, _)| *name == group) {
            Some((_, entries)) => entries.push((key, label)),
            None => groups.push((group, vec![(key, label)])),
        }
    }

    fn action(&mut self, group: &'static str, bindings: &ActionKeybinds, label: &'static str) {
        let prefix = prefix_labels(bindings);
        if !prefix.is_empty() {
            self.push(true, group, prefix.join(" / "), Cow::Borrowed(label));
        }
        let direct = direct_labels(bindings);
        if !direct.is_empty() {
            self.push(false, group, direct.join(" / "), Cow::Borrowed(label));
        }
    }

    /// A family of related actions (focus left/down/up/right). When every
    /// member has a key in a section, they share one row; otherwise each bound
    /// member gets its own row.
    fn family(
        &mut self,
        group: &'static str,
        members: &[(&ActionKeybinds, &'static str)],
        joined_label: &'static str,
    ) {
        for prefix in [true, false] {
            let keys = members
                .iter()
                .map(|(bindings, _)| {
                    let labels = if prefix {
                        prefix_labels(bindings)
                    } else {
                        direct_labels(bindings)
                    };
                    labels.into_iter().next()
                })
                .collect::<Vec<_>>();
            if keys.iter().all(Option::is_some) {
                let keys = keys.into_iter().flatten().collect::<Vec<_>>();
                let separator = if keys.len() > 2 && keys.iter().all(|key| key.chars().count() == 1)
                {
                    " "
                } else {
                    " / "
                };
                self.push(
                    prefix,
                    group,
                    keys.join(separator),
                    Cow::Borrowed(joined_label),
                );
            } else {
                for ((_, label), key) in members.iter().zip(keys) {
                    if let Some(key) = key {
                        self.push(prefix, group, key, Cow::Borrowed(label));
                    }
                }
            }
        }
    }

    fn indexed(&mut self, group: &'static str, bindings: &[IndexedKeybind], label: &'static str) {
        for prefix in [true, false] {
            let labels = indexed_labels(bindings, prefix);
            if !labels.is_empty() {
                self.push(prefix, group, labels.join(" / "), Cow::Borrowed(label));
            }
        }
    }

    fn finish(mut self) -> Vec<KeybindHelpGroup> {
        let order = |name: &&'static str| {
            GROUP_ORDER
                .iter()
                .position(|candidate| candidate == name)
                .unwrap_or(GROUP_ORDER.len())
        };
        self.prefix.sort_by_key(|(name, _)| order(name));
        self.direct.sort_by_key(|(name, _)| order(name));
        self.prefix
            .into_iter()
            .map(|(name, entries)| (KeybindHelpSection::Prefix, name, entries))
            .chain(
                self.direct
                    .into_iter()
                    .map(|(name, entries)| (KeybindHelpSection::Direct, name, entries)),
            )
            .collect()
    }
}

/// The cheat-sheet: prefix commands and direct shortcuts grouped by Panes,
/// Tabs, Workspaces, Agents and Search & misc, then mode keys and mouse
/// gestures. Every key comes from the live binding table; unbound actions are
/// left out.
pub(crate) fn keybind_help_groups(
    keybinds: &Keybinds,
    prefixes: &[crate::config::KeyCombo],
) -> Vec<KeybindHelpGroup> {
    let k = keybinds;
    let mut help = HelpBuilder::default();

    help.action(PANES, &k.split_vertical, "split right");
    help.action(PANES, &k.split_horizontal, "split down");
    help.action(PANES, &k.close_pane, "close pane");
    help.action(PANES, &k.zoom, "zoom pane");
    help.family(
        PANES,
        &[
            (&k.focus_pane_left, "focus pane left"),
            (&k.focus_pane_down, "focus pane down"),
            (&k.focus_pane_up, "focus pane up"),
            (&k.focus_pane_right, "focus pane right"),
        ],
        "focus pane ← ↓ ↑ →",
    );
    help.family(
        PANES,
        &[
            (&k.swap_pane_left, "swap pane left"),
            (&k.swap_pane_down, "swap pane down"),
            (&k.swap_pane_up, "swap pane up"),
            (&k.swap_pane_right, "swap pane right"),
        ],
        "swap pane ← ↓ ↑ →",
    );
    help.family(
        PANES,
        &[
            (&k.cycle_pane_next, "cycle pane next"),
            (&k.cycle_pane_previous, "cycle pane previous"),
        ],
        "cycle panes next / previous",
    );
    help.action(PANES, &k.last_pane, "last pane");
    help.action(PANES, &k.resize_mode, "resize mode");
    help.family(
        PANES,
        &[
            (&k.resize_pane_left, "resize pane left"),
            (&k.resize_pane_down, "resize pane down"),
            (&k.resize_pane_up, "resize pane up"),
            (&k.resize_pane_right, "resize pane right"),
        ],
        "resize pane ← ↓ ↑ →",
    );
    help.action(PANES, &k.rename_pane, "rename pane");
    help.action(PANES, &k.copy_mode, "copy mode / scrollback");
    help.action(PANES, &k.edit_scrollback, "edit scrollback");
    help.action(PANES, &k.clear_pane, "clear pane");

    help.action(TABS, &k.new_tab, "new tab");
    help.family(
        TABS,
        &[(&k.next_tab, "next tab"), (&k.previous_tab, "previous tab")],
        "next / previous tab",
    );
    help.indexed(TABS, &k.switch_tab, "switch tab 1-9");
    help.action(TABS, &k.rename_tab, "rename tab");
    help.family(
        TABS,
        &[
            (&k.move_tab_previous, "move tab left"),
            (&k.move_tab_next, "move tab right"),
        ],
        "move tab left / right",
    );
    help.action(TABS, &k.close_tab, "close tab");

    help.action(WORKSPACES, &k.workspace_picker, "workspace navigation");
    help.action(WORKSPACES, &k.new_workspace, "new workspace");
    help.action(WORKSPACES, &k.rename_workspace, "rename workspace");
    help.action(WORKSPACES, &k.close_workspace, "close workspace");
    help.family(
        WORKSPACES,
        &[
            (&k.next_workspace, "next workspace"),
            (&k.previous_workspace, "previous workspace"),
        ],
        "next / previous workspace",
    );
    help.indexed(WORKSPACES, &k.switch_workspace, "switch workspace 1-9");
    help.action(WORKSPACES, &k.new_worktree, "new worktree");
    help.action(WORKSPACES, &k.open_worktree, "open worktree");
    help.action(WORKSPACES, &k.remove_worktree, "delete worktree checkout");
    help.action(WORKSPACES, &k.toggle_sidebar, "toggle sidebar « »");

    help.family(
        AGENTS,
        &[
            (&k.next_agent, "next agent"),
            (&k.previous_agent, "previous agent"),
        ],
        "next / previous agent",
    );
    help.action(AGENTS, &k.next_blocked_agent, "next blocked agent");
    help.action(AGENTS, &k.show_board, "show jonggrang board");
    help.action(AGENTS, &k.toggle_board, "hide / show jonggrang board");
    help.action(AGENTS, &k.hide_agent, "hide jonggrang agent pane");
    help.action(AGENTS, &k.send_to_lead, "send copied text to the lead");
    help.action(
        AGENTS,
        &k.show_hidden_agent,
        "show a hidden jonggrang agent",
    );
    help.action(AGENTS, &k.pane_menu, "pane menu (right-click menu)");
    help.action(AGENTS, &k.sessions, "sessions: status, jump, stop, remove");
    help.action(
        AGENTS,
        &k.activity,
        "activity: blocked, working, finished panes",
    );
    help.indexed(AGENTS, &k.focus_agent, "focus agent 1-9");
    help.action(AGENTS, &k.goto, "find agent, pane or workspace");
    help.action(AGENTS, &k.open_notification_target, "jump to notification");

    help.action(MISC, &k.help, "this cheat-sheet");
    help.action(MISC, &k.settings, "settings");
    help.action(MISC, &k.reload_config, "reload config");
    help.action(MISC, &k.detach, "detach");
    for command in &k.custom_commands {
        let label = command
            .description
            .clone()
            .map(Cow::Owned)
            .unwrap_or(Cow::Borrowed("custom command"));
        let prefix = prefix_labels(&command.bindings);
        if !prefix.is_empty() {
            help.push(true, "Custom commands", prefix.join(" / "), label.clone());
        }
        let direct = direct_labels(&command.bindings);
        if !direct.is_empty() {
            help.push(false, "Custom commands", direct.join(" / "), label);
        }
    }

    let mut groups = help.finish();
    // The prefix explanation opens the direct section.
    let first_direct = groups
        .iter()
        .position(|(section, _, _)| *section == KeybindHelpSection::Direct)
        .unwrap_or(groups.len());
    groups.insert(
        first_direct,
        (
            KeybindHelpSection::Direct,
            "Prefix",
            vec![
                entry(
                    crate::config::format_prefix_combos(prefixes),
                    "enter prefix mode",
                ),
                entry(
                    {
                        let primary = prefixes
                            .first()
                            .copied()
                            .map(crate::config::format_key_combo)
                            .unwrap_or_else(|| "prefix".to_owned());
                        format!("{primary} {primary}")
                    },
                    "send the prefix key to the pane",
                ),
            ],
        ),
    );

    let navigate = &k.navigate;
    groups.push((
        KeybindHelpSection::Modes,
        "Navigate mode",
        vec![
            entry("esc", "back to the pane"),
            entry(
                format!(
                    "{} / {}",
                    binding_label(&navigate.workspace_up),
                    binding_label(&navigate.workspace_down)
                ),
                "workspace list",
            ),
            entry(
                format!(
                    "{} / {} / {} / {}",
                    binding_label(&navigate.pane_left),
                    binding_label(&navigate.pane_down),
                    binding_label(&navigate.pane_up),
                    binding_label(&navigate.pane_right)
                ),
                "move focus",
            ),
            entry("tab / shift+tab", "cycle pane"),
            entry("enter", "open workspace"),
            entry("1..9", "switch workspace"),
        ],
    ));
    groups.push((
        KeybindHelpSection::Modes,
        "Resize mode",
        vec![
            entry("h / l", "narrower / wider"),
            entry("j / k", "taller / shorter"),
            entry("esc", "done"),
        ],
    ));
    groups.push((
        KeybindHelpSection::Modes,
        "Copy mode",
        vec![
            entry("hjkl w b e { }", "move"),
            entry("/ ?", "search forward / back"),
            entry("n / N", "next / previous match"),
            entry("v / space", "start selection"),
            entry("y / enter", "copy"),
            entry("q / esc", "exit"),
        ],
    ));
    groups.push((
        KeybindHelpSection::Modes,
        "Mouse",
        vec![
            entry("click", "focus pane, switch workspace, tab or agent"),
            entry("drag border", "resize panes"),
            entry("drag tab", "reorder tabs"),
            entry("right-click", "context menu"),
            entry("wheel", "scroll back"),
        ],
    ));
    groups
}

fn binding_label(bindings: &ActionKeybinds) -> String {
    bindings.label().unwrap_or_else(|| "unset".to_owned())
}

pub(crate) fn filter_keybind_help_groups(
    groups: Vec<KeybindHelpGroup>,
    query: &str,
) -> Vec<KeybindHelpGroup> {
    if query.is_empty() {
        return groups;
    }
    let query = query.to_lowercase();
    groups
        .into_iter()
        .filter_map(|(section, group, entries)| {
            let entries = entries
                .into_iter()
                .filter(|(key, label)| {
                    key.to_lowercase().contains(&query) || label.to_lowercase().contains(&query)
                })
                .collect::<Vec<_>>();
            (!entries.is_empty()).then_some((section, group, entries))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn groups() -> Vec<KeybindHelpGroup> {
        vec![
            (
                KeybindHelpSection::Prefix,
                "workspaces / tabs",
                vec![entry("w", "workspace navigation"), entry("c", "new tab")],
            ),
            (
                KeybindHelpSection::Prefix,
                "panes",
                vec![entry("v", "split vertical"), entry("x", "close pane")],
            ),
        ]
    }

    #[test]
    fn text_char_prefers_generated_text_then_alternate_then_code() {
        let parse = |bytes: &str| {
            crate::input::parse_terminal_key_sequence(bytes)
                .unwrap_or_else(|| panic!("{bytes:?} parses"))
        };
        for (bytes, want) in [
            // Shift+/ typing `?` with no shifted alternate.
            ("\x1b[47;2;63u", Some('?')),
            ("\x1b[47u", Some('/')),
            ("/", Some('/')),
            // Portuguese Shift+7: alternate and text agree.
            ("\x1b[55:47;2;47u", Some('/')),
            ("\x1b[55:47;2u", Some('/')),
            ("\x1b[55;2u", Some('7')),
            ("\x1b[47;5u", None),
            ("\x1b[47;3u", None),
        ] {
            assert_eq!(keybind_help_text_char(&parse(bytes)), want, "{bytes:?}");
        }
    }

    #[test]
    fn filter_matches_labels_and_shortcuts_case_insensitively() {
        let filtered = filter_keybind_help_groups(groups(), "WoRk");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].2[0].1, "workspace navigation");

        let filtered = filter_keybind_help_groups(groups(), "x");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].2[0].1, "close pane");
        assert!(filter_keybind_help_groups(groups(), "panes").is_empty());
    }

    #[test]
    fn help_lists_every_configured_prefix() {
        let groups = keybind_help_groups(
            &Keybinds::default(),
            &[
                (KeyCode::Char(' '), KeyModifiers::CONTROL),
                (KeyCode::Char('s'), KeyModifiers::CONTROL),
            ],
        );
        let prefix = groups
            .iter()
            .find(|(section, name, _)| *section == KeybindHelpSection::Direct && *name == "Prefix")
            .expect("prefix group");
        assert_eq!(prefix.2[0].0, "ctrl+space / ctrl+s");
        assert_eq!(prefix.2[0].1, "enter prefix mode");
    }

    #[test]
    fn cheat_sheet_splits_prefix_and_direct_keys_by_group() {
        let mut config = crate::config::Config::default();
        config.keys.next_agent = crate::config::BindingConfig::one("alt+n");
        let groups = keybind_help_groups(
            &config.keybinds(),
            &[(KeyCode::Char('b'), KeyModifiers::CONTROL)],
        );
        let names = groups
            .iter()
            .map(|(section, name, _)| (*section, *name))
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            [
                (KeybindHelpSection::Prefix, "Panes"),
                (KeybindHelpSection::Prefix, "Tabs"),
                (KeybindHelpSection::Prefix, "Workspaces"),
                (KeybindHelpSection::Prefix, "Agents"),
                (KeybindHelpSection::Prefix, "Search & misc"),
                (KeybindHelpSection::Direct, "Prefix"),
                // alt+left / alt+right: previous / next tab.
                (KeybindHelpSection::Direct, "Tabs"),
                (KeybindHelpSection::Direct, "Agents"),
                (KeybindHelpSection::Modes, "Navigate mode"),
                (KeybindHelpSection::Modes, "Resize mode"),
                (KeybindHelpSection::Modes, "Copy mode"),
                (KeybindHelpSection::Modes, "Mouse"),
            ]
        );
        let panes = &groups[0].2;
        assert_eq!(panes[0], entry("v", "split right"));
        assert_eq!(panes[1], entry("-", "split down"));
        assert!(panes.contains(&entry("h j k l", "focus pane ← ↓ ↑ →")));
        assert!(panes.contains(&entry("H J K L", "swap pane ← ↓ ↑ →")));
        assert!(groups[1].2.contains(&entry("n / p", "next / previous tab")));
        assert!(groups[3].2.contains(&entry("B", "next blocked agent")));
        assert!(groups[3].2.contains(&entry("a", "show jonggrang board")));
        assert!(groups[3]
            .2
            .contains(&entry("i", "hide jonggrang agent pane")));
        assert!(groups[3]
            .2
            .contains(&entry("I", "show a hidden jonggrang agent")));
        assert!(groups[3]
            .2
            .contains(&entry("m", "pane menu (right-click menu)")));
        assert_eq!(
            groups[6].2,
            [entry("alt+right / alt+left", "next / previous tab")]
        );
        let direct_agents = &groups[7].2;
        assert!(
            direct_agents.contains(&entry("shift+f10 / menu", "pane menu (right-click menu)")),
            "{direct_agents:?}"
        );
        assert_eq!(direct_agents[0], entry("alt+n", "next agent"));
    }
}
