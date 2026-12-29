//! Which graphics protocol the outer terminal speaks.
//!
//! Each rendered client detects its own terminal when it attaches: several
//! clients may attach to one server from different terminals (and over SSH or
//! the tunnel), so the answer is per client, never per server.
//!
//! Detection asks the terminal first: a kitty graphics query (`a=q`, a 1x1
//! image that is never stored) followed by DA1. Terminals answer in order, so
//! a DA1 reply without a kitty reply before it means "no kitty graphics"; DA1
//! attribute 4 means sixel. When the terminal does not answer at all (no
//! probe, a timeout, Windows), environment hints decide.
//!
//! Only kitty graphics are delivered today. iTerm2 and sixel are reported but
//! left off: candi never writes graphics escapes to a terminal that would
//! print them as text.

use std::fmt;

/// Image id of the startup query; replies carrying another id are not ours.
pub(crate) const KITTY_QUERY_ID: u32 = 31;

/// The kitty graphics support query: a 1x1 RGB image, `a=q` so it is only
/// validated, never stored or shown.
pub(crate) const KITTY_GRAPHICS_QUERY: &[u8] = b"\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\";

/// Primary device attributes request.
pub(crate) const DA1_QUERY: &[u8] = b"\x1b[c";

/// The `terminal.kitty_graphics` setting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum KittyGraphicsSetting {
    /// Deliver images to clients whose terminal supports kitty graphics.
    #[default]
    Auto,
    /// Always deliver, without asking the terminal.
    On,
    /// Never deliver; panes are not told images work.
    Off,
}

impl KittyGraphicsSetting {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::On => "true",
            Self::Off => "false",
        }
    }
}

impl From<bool> for KittyGraphicsSetting {
    fn from(enabled: bool) -> Self {
        if enabled {
            Self::On
        } else {
            Self::Off
        }
    }
}

impl<'de> serde::Deserialize<'de> for KittyGraphicsSetting {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Bool(bool),
            Text(String),
        }
        match Raw::deserialize(deserializer)? {
            Raw::Bool(enabled) => Ok(enabled.into()),
            Raw::Text(text) => match text.to_ascii_lowercase().as_str() {
                "auto" => Ok(Self::Auto),
                "true" | "on" => Ok(Self::On),
                "false" | "off" => Ok(Self::Off),
                other => Err(serde::de::Error::custom(format!(
                    "kitty_graphics must be true, false or \"auto\", not {other:?}"
                ))),
            },
        }
    }
}

/// A graphics protocol an outer terminal can speak.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphicsProtocol {
    Kitty,
    Iterm2,
    Sixel,
    None,
}

impl GraphicsProtocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Kitty => "kitty",
            Self::Iterm2 => "iterm2",
            Self::Sixel => "sixel",
            Self::None => "none",
        }
    }
}

impl fmt::Display for GraphicsProtocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How the protocol was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectionSource {
    /// The terminal answered the probe.
    Probe,
    /// The terminal did not answer; environment variables decided.
    Environment,
}

/// What the startup probe saw.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct GraphicsProbe {
    /// The terminal answered the kitty graphics query.
    pub kitty: bool,
    /// DA1 attributes; `None` when the terminal did not answer DA1.
    pub da1: Option<Vec<u16>>,
}

impl GraphicsProbe {
    /// Records one terminal reply: the body of an APC string (between `ESC _`
    /// and `ESC \`) or of a DA1 report (between `ESC [ ?` and `c`). Returns
    /// whether it was a graphics probe reply.
    pub(crate) fn record_apc(&mut self, body: &[u8]) -> bool {
        if parse_kitty_query_reply(body).is_some() {
            self.kitty = true;
            return true;
        }
        false
    }

    pub(crate) fn record_da1(&mut self, body: &[u8]) {
        self.da1 = Some(parse_da1_attributes(body));
    }
}

/// The kitty query reply: `G` + keys + `;` + message, e.g. `Gi=31;OK`.
/// `Some(ok)` when it answers our query id, `None` otherwise. Any reply means
/// the terminal parses kitty graphics, even an error about the payload.
pub(crate) fn parse_kitty_query_reply(body: &[u8]) -> Option<bool> {
    let rest = body.strip_prefix(b"G")?;
    let (keys, message) = match rest.iter().position(|byte| *byte == b';') {
        Some(split) => (&rest[..split], &rest[split + 1..]),
        None => (rest, &[][..]),
    };
    let id = keys.split(|byte| *byte == b',').find_map(|pair| {
        let value = pair.strip_prefix(b"i=")?;
        std::str::from_utf8(value).ok()?.parse::<u32>().ok()
    })?;
    (id == KITTY_QUERY_ID).then(|| message == b"OK")
}

/// DA1 attributes from the body of `CSI ? Ps ; ... c`.
pub(crate) fn parse_da1_attributes(body: &[u8]) -> Vec<u16> {
    body.split(|byte| *byte == b';')
        .filter_map(|field| std::str::from_utf8(field).ok()?.parse().ok())
        .collect()
}

/// The protocol environment variables suggest, for when the terminal does not
/// answer. Only variables the outer terminal sets itself are trusted.
pub(crate) fn protocol_from_env(get: impl Fn(&str) -> Option<String>) -> GraphicsProtocol {
    let set = |key: &str| get(key).is_some_and(|value| !value.is_empty());
    let lower = |key: &str| get(key).unwrap_or_default().to_ascii_lowercase();
    let term_program = lower("TERM_PROGRAM");
    let term = lower("TERM");
    if get("CANDI_IMAGE_PROTOCOL").as_deref() == Some("kitty")
        || set("KITTY_WINDOW_ID")
        || term_program == "kitty"
        || term == "xterm-kitty"
        || term_program == "ghostty"
        || term.contains("ghostty")
        || set("GHOSTTY_RESOURCES_DIR")
        || term_program == "wezterm"
        || set("WEZTERM_PANE")
    {
        return GraphicsProtocol::Kitty;
    }
    if term_program == "iterm.app" || set("ITERM_SESSION_ID") || lower("LC_TERMINAL") == "iterm2" {
        return GraphicsProtocol::Iterm2;
    }
    GraphicsProtocol::None
}

/// The protocol of one client's outer terminal and whether candi sends it images.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphicsDetection {
    pub protocol: GraphicsProtocol,
    pub source: DetectionSource,
    pub setting: KittyGraphicsSetting,
    /// Candi delivers kitty graphics to this client.
    pub enabled: bool,
}

impl GraphicsDetection {
    /// One line for status and `jonggrang doctor`, e.g. `kitty (detected)`.
    pub fn summary(&self) -> String {
        let how = match self.source {
            DetectionSource::Probe => "detected",
            DetectionSource::Environment => "from environment",
        };
        match (self.setting, self.protocol) {
            (KittyGraphicsSetting::Off, protocol) => {
                format!("off (terminal.kitty_graphics = false; terminal: {protocol}, {how})")
            }
            (KittyGraphicsSetting::On, GraphicsProtocol::Kitty) => {
                format!("kitty ({how}, forced on by config)")
            }
            (KittyGraphicsSetting::On, protocol) => {
                format!("kitty (forced on by config; terminal: {protocol}, {how})")
            }
            (KittyGraphicsSetting::Auto, GraphicsProtocol::Kitty) => format!("kitty ({how})"),
            (
                KittyGraphicsSetting::Auto,
                protocol @ (GraphicsProtocol::Iterm2 | GraphicsProtocol::Sixel),
            ) => {
                format!("{protocol} ({how}; not supported yet, images off)")
            }
            (KittyGraphicsSetting::Auto, GraphicsProtocol::None) => {
                format!("none ({how}; images off)")
            }
        }
    }
}

/// Decides one client's graphics from its probe and environment hints.
pub(crate) fn decide(
    setting: KittyGraphicsSetting,
    probe: &GraphicsProbe,
    env_protocol: GraphicsProtocol,
) -> GraphicsDetection {
    let (protocol, source) = if probe.kitty {
        (GraphicsProtocol::Kitty, DetectionSource::Probe)
    } else if let Some(attributes) = &probe.da1 {
        // The terminal answered DA1 without answering the kitty query first.
        // iTerm2 does not advertise its inline images in DA1: take the hint.
        if env_protocol == GraphicsProtocol::Iterm2 {
            (GraphicsProtocol::Iterm2, DetectionSource::Environment)
        } else if attributes.contains(&4) {
            (GraphicsProtocol::Sixel, DetectionSource::Probe)
        } else {
            (GraphicsProtocol::None, DetectionSource::Probe)
        }
    } else {
        (env_protocol, DetectionSource::Environment)
    };
    let enabled = match setting {
        KittyGraphicsSetting::On => true,
        KittyGraphicsSetting::Off => false,
        KittyGraphicsSetting::Auto => protocol == GraphicsProtocol::Kitty,
    };
    GraphicsDetection {
        protocol,
        source,
        setting,
        enabled,
    }
}

/// Finds probe replies in raw terminal input without consuming it.
pub(crate) fn scan_probe_replies(bytes: &[u8], probe: &mut GraphicsProbe) {
    let mut offset = 0;
    while offset < bytes.len() {
        let rest = &bytes[offset..];
        if let Some(body) = rest.strip_prefix(b"\x1b_") {
            let Some(end) = body.windows(2).position(|pair| pair == b"\x1b\\") else {
                return;
            };
            probe.record_apc(&body[..end]);
            offset += 2 + end + 2;
            continue;
        }
        if let Some(body) = rest.strip_prefix(b"\x1b[?") {
            let len = body
                .iter()
                .take_while(|byte| byte.is_ascii_digit() || **byte == b';')
                .count();
            if body.get(len) == Some(&b'c') && len > 0 {
                probe.record_da1(&body[..len]);
                offset += 3 + len + 1;
                continue;
            }
        }
        offset += 1;
    }
}

/// Detects the terminal on this process's stdin/stdout, for reports such as
/// `jonggrang doctor`. Probes only when both are a terminal; otherwise the
/// environment decides. The setting comes from candi's config.
pub fn detect_current_terminal() -> GraphicsDetection {
    let setting = crate::config::Config::load()
        .config
        .kitty_graphics_setting();
    let probe = probe_current_terminal().unwrap_or_default();
    decide(
        setting,
        &probe,
        protocol_from_env(|key| std::env::var(key).ok()),
    )
}

/// [`detect_current_terminal`] without asking the terminal.
pub fn detect_from_environment() -> GraphicsDetection {
    let setting = crate::config::Config::load()
        .config
        .kitty_graphics_setting();
    decide(
        setting,
        &GraphicsProbe::default(),
        protocol_from_env(|key| std::env::var(key).ok()),
    )
}

#[cfg(unix)]
fn probe_current_terminal() -> Option<GraphicsProbe> {
    use std::io::{IsTerminal as _, Write as _};
    use std::os::fd::AsRawFd as _;
    use std::time::{Duration, Instant};

    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return None;
    }
    crossterm::terminal::enable_raw_mode().ok()?;
    let mut probe = GraphicsProbe::default();
    let mut stdout = std::io::stdout();
    let written = stdout
        .write_all(KITTY_GRAPHICS_QUERY)
        .and_then(|()| stdout.write_all(DA1_QUERY))
        .and_then(|()| stdout.flush());
    if written.is_ok() {
        let fd = std::io::stdin().as_raw_fd();
        let deadline = Instant::now() + Duration::from_millis(300);
        let mut input = Vec::new();
        while probe.da1.is_none() && input.len() < 64 * 1024 {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let timeout_ms = remaining.as_millis().clamp(1, i32::MAX as u128) as i32;
            match crate::platform::poll_fd_readable(fd, timeout_ms) {
                Ok(true) => {}
                Ok(false) => break,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
            let mut scratch = [0u8; 1024];
            match crate::platform::read_fd(fd, &mut scratch) {
                Ok(0) => break,
                Ok(read) => {
                    input.extend_from_slice(&scratch[..read]);
                    probe = GraphicsProbe::default();
                    scan_probe_replies(&input, &mut probe);
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    }
    let _ = crossterm::terminal::disable_raw_mode();
    Some(probe)
}

#[cfg(not(unix))]
fn probe_current_terminal() -> Option<GraphicsProbe> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |key| {
            pairs
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| value.to_string())
        }
    }

    #[test]
    fn kitty_reply_parser_matches_only_our_query() {
        assert_eq!(parse_kitty_query_reply(b"Gi=31;OK"), Some(true));
        assert_eq!(
            parse_kitty_query_reply(b"Gi=31;EINVAL:bad payload"),
            Some(false)
        );
        assert_eq!(parse_kitty_query_reply(b"Gi=31,p=0;OK"), Some(true));
        assert_eq!(parse_kitty_query_reply(b"Gi=7;OK"), None);
        assert_eq!(parse_kitty_query_reply(b"Ga=q;OK"), None);
        assert_eq!(parse_kitty_query_reply(b"Xi=31;OK"), None);
    }

    #[test]
    fn da1_parser_reads_attributes() {
        assert_eq!(parse_da1_attributes(b"62;4;22"), vec![62, 4, 22]);
        assert_eq!(parse_da1_attributes(b"6"), vec![6]);
        assert!(parse_da1_attributes(b"").is_empty());
    }

    #[test]
    fn scan_finds_kitty_reply_then_da1() {
        let mut probe = GraphicsProbe::default();
        scan_probe_replies(b"x\x1b_Gi=31;OK\x1b\\\x1b[?62;22c", &mut probe);
        assert!(probe.kitty);
        assert_eq!(probe.da1, Some(vec![62, 22]));

        let mut probe = GraphicsProbe::default();
        scan_probe_replies(b"\x1b[?65;4;1c", &mut probe);
        assert!(!probe.kitty);
        assert_eq!(probe.da1, Some(vec![65, 4, 1]));

        let mut partial = GraphicsProbe::default();
        scan_probe_replies(b"\x1b_Gi=31;O", &mut partial);
        assert_eq!(partial, GraphicsProbe::default());
    }

    #[test]
    fn env_hints_name_the_terminal() {
        assert_eq!(
            protocol_from_env(env(&[("KITTY_WINDOW_ID", "1")])),
            GraphicsProtocol::Kitty
        );
        assert_eq!(
            protocol_from_env(env(&[("TERM_PROGRAM", "ghostty")])),
            GraphicsProtocol::Kitty
        );
        assert_eq!(
            protocol_from_env(env(&[("GHOSTTY_RESOURCES_DIR", "/x")])),
            GraphicsProtocol::Kitty
        );
        assert_eq!(
            protocol_from_env(env(&[("TERM_PROGRAM", "WezTerm")])),
            GraphicsProtocol::Kitty
        );
        assert_eq!(
            protocol_from_env(env(&[("CANDI_IMAGE_PROTOCOL", "kitty")])),
            GraphicsProtocol::Kitty
        );
        assert_eq!(
            protocol_from_env(env(&[("TERM_PROGRAM", "iTerm.app")])),
            GraphicsProtocol::Iterm2
        );
        assert_eq!(
            protocol_from_env(env(&[("LC_TERMINAL", "iTerm2")])),
            GraphicsProtocol::Iterm2
        );
        assert_eq!(
            protocol_from_env(env(&[("TERM_PROGRAM", "candi")])),
            GraphicsProtocol::None
        );
        assert_eq!(
            protocol_from_env(env(&[("KITTY_WINDOW_ID", "")])),
            GraphicsProtocol::None
        );
        assert_eq!(protocol_from_env(env(&[])), GraphicsProtocol::None);
    }

    #[test]
    fn auto_follows_the_probe_before_the_environment() {
        let kitty = GraphicsProbe {
            kitty: true,
            da1: Some(vec![62]),
        };
        let d = decide(KittyGraphicsSetting::Auto, &kitty, GraphicsProtocol::None);
        assert_eq!(
            (d.protocol, d.source, d.enabled),
            (GraphicsProtocol::Kitty, DetectionSource::Probe, true)
        );
        assert_eq!(d.summary(), "kitty (detected)");

        // Answered DA1 but not the kitty query: a kitty hint in the env
        // (e.g. leaked through tmux) must not turn images on.
        let plain = GraphicsProbe {
            kitty: false,
            da1: Some(vec![62, 22]),
        };
        let d = decide(KittyGraphicsSetting::Auto, &plain, GraphicsProtocol::Kitty);
        assert_eq!((d.protocol, d.enabled), (GraphicsProtocol::None, false));

        let sixel = GraphicsProbe {
            kitty: false,
            da1: Some(vec![62, 4]),
        };
        let d = decide(KittyGraphicsSetting::Auto, &sixel, GraphicsProtocol::None);
        assert_eq!((d.protocol, d.enabled), (GraphicsProtocol::Sixel, false));
        assert_eq!(
            d.summary(),
            "sixel (detected; not supported yet, images off)"
        );

        let d = decide(KittyGraphicsSetting::Auto, &plain, GraphicsProtocol::Iterm2);
        assert_eq!((d.protocol, d.enabled), (GraphicsProtocol::Iterm2, false));
        assert_eq!(
            d.summary(),
            "iterm2 (from environment; not supported yet, images off)"
        );
    }

    #[test]
    fn auto_falls_back_to_the_environment_without_answers() {
        let silent = GraphicsProbe::default();
        let d = decide(KittyGraphicsSetting::Auto, &silent, GraphicsProtocol::Kitty);
        assert_eq!(
            (d.protocol, d.source, d.enabled),
            (GraphicsProtocol::Kitty, DetectionSource::Environment, true)
        );
        let d = decide(KittyGraphicsSetting::Auto, &silent, GraphicsProtocol::None);
        assert!(!d.enabled);
        assert_eq!(d.summary(), "none (from environment; images off)");
    }

    #[test]
    fn config_forces_either_way() {
        let silent = GraphicsProbe::default();
        let on = decide(KittyGraphicsSetting::On, &silent, GraphicsProtocol::None);
        assert!(on.enabled);
        assert_eq!(
            on.summary(),
            "kitty (forced on by config; terminal: none, from environment)"
        );
        let kitty = GraphicsProbe {
            kitty: true,
            da1: Some(vec![1]),
        };
        let off = decide(KittyGraphicsSetting::Off, &kitty, GraphicsProtocol::Kitty);
        assert!(!off.enabled);
        assert!(off
            .summary()
            .starts_with("off (terminal.kitty_graphics = false"));
    }

    #[test]
    fn setting_parses_bool_and_auto() {
        #[derive(serde::Deserialize)]
        struct Holder {
            kitty_graphics: KittyGraphicsSetting,
        }
        let parse = |text: &str| toml::from_str::<Holder>(text).map(|h| h.kitty_graphics);
        assert_eq!(
            parse("kitty_graphics = true").unwrap(),
            KittyGraphicsSetting::On
        );
        assert_eq!(
            parse("kitty_graphics = false").unwrap(),
            KittyGraphicsSetting::Off
        );
        assert_eq!(
            parse("kitty_graphics = \"auto\"").unwrap(),
            KittyGraphicsSetting::Auto
        );
        assert!(parse("kitty_graphics = \"maybe\"").is_err());
    }
}
