//! The pairing URI (`docs/protocol.md`, "Pairing URI"): what `jonggrang
//! tunnel pair` shows as a QR code, so a phone can scan it instead of
//! typing the ticket (or host id and address) and the one-time code.
//!
//! ```text
//! jonggrang://pair?v=1&ticket=jgt1…&code=ABCD-EFGH&mode=control&name=box&expires=1767225600
//! jonggrang://pair?v=1&lite=1&host=<hex id>&addr=192.168.1.5:7394&ws=ws://…&code=ABCD-EFGH
//! jonggrang://pair?v=1&ticket=jgt1…&addr=192.168.1.5:7394&code=ABCD-EFGH
//! ```
//!
//! An iroh URI may also carry the host's lite addresses (`addr`, `ws`):
//! the same host (its id is the ticket's endpoint id) when it also runs
//! `tunnel up --lite`, for a client without iroh or when iroh is
//! unreachable.
//!
//! The URI carries nothing the printed text does not: the code is still
//! one-time and short-lived, and the host user still approves the device.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;

use crate::Mode;

/// The scheme and host every pairing URI starts with.
pub const PAIR_URI_PREFIX: &str = "jonggrang://pair";
/// The URI version this crate writes and reads (`v=1`).
pub const PAIR_URI_VERSION: u32 = 1;

/// How the device reaches the host it pairs with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairTarget {
    /// An iroh host: its ticket (`jgt1…`), and the lite addresses of the
    /// same host if it also listens on the lite transport.
    Iroh {
        /// The ticket, as `tunnel pair` printed it.
        ticket: String,
        /// Lite TCP addresses (`HOST:PORT`) of the same host, if any.
        addrs: Vec<String>,
        /// Lite WebSocket URLs of the same host, if any.
        ws: Vec<String>,
    },
    /// A host on the lite transport (`lite=1`).
    Lite {
        /// The host id: 64 lower-case hex digits.
        host: String,
        /// TCP addresses (`HOST:PORT`), in the host's order.
        addrs: Vec<String>,
        /// WebSocket URLs (`ws://HOST:PORT/jonggrang-lite/1`).
        ws: Vec<String>,
    },
}

/// A parsed pairing URI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairUri {
    /// Where to pair.
    pub target: PairTarget,
    /// The one-time code (`ABCD-EFGH`).
    pub code: String,
    /// The mode the host offers (informational: the host decides).
    pub mode: Option<Mode>,
    /// The host's label (its hostname), to show before pairing.
    pub name: Option<String>,
    /// When the one-time code expires, in Unix seconds (not the pairing's
    /// expiry).
    pub expires: Option<u64>,
}

/// Why a string is not a pairing URI this crate can use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairUriError {
    /// Not `jonggrang://pair?…`.
    Scheme,
    /// `v` is missing or not a number.
    NoVersion,
    /// A newer URI version (`v` > 1): update the app.
    Version(u32),
    /// A required parameter is missing or empty (`ticket`, `host`, `code`,
    /// an address).
    Missing(&'static str),
    /// A parameter that does not parse (bad percent-escape, mode, host id,
    /// `expires`).
    Invalid(&'static str),
}

impl fmt::Display for PairUriError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PairUriError::Scheme => write!(f, "not a jonggrang pairing URI (want {PAIR_URI_PREFIX}?…)"),
            PairUriError::NoVersion => f.write_str("pairing URI without a version (v=1)"),
            PairUriError::Version(v) => write!(
                f,
                "pairing URI version {v} is newer than this client understands ({PAIR_URI_VERSION}): update it"
            ),
            PairUriError::Missing(p) => write!(f, "pairing URI without {p}"),
            PairUriError::Invalid(p) => write!(f, "pairing URI with a bad {p}"),
        }
    }
}

/// Percent-encodes a query value: RFC 3986 unreserved characters and
/// `:` `/` `@` stay as they are, every other byte becomes `%XX`.
pub fn encode_component(s: &str, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || b"-._~:/@".contains(&b) {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 15) as usize] as char);
        }
    }
}

/// Decodes a query value: `%XX` escapes and `+` as a space; the result
/// must be UTF-8.
pub fn decode_component(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => {
                let h = |c: u8| (c as char).to_digit(16);
                let hi = h(*b.get(i + 1)?)?;
                let lo = h(*b.get(i + 2)?)?;
                out.push((hi * 16 + lo) as u8);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

impl PairUri {
    /// Parses a pairing URI. Surrounding whitespace, a fragment and unknown
    /// parameters are ignored; the scheme and `pair` match in any case; of
    /// a parameter given twice the first counts (`addr` and `ws` repeat).
    pub fn parse(text: &str) -> Result<PairUri, PairUriError> {
        let s = text.trim();
        let s = s.split('#').next().unwrap_or("");
        let n = PAIR_URI_PREFIX.len();
        if s.len() < n || !s.is_char_boundary(n) || !s[..n].eq_ignore_ascii_case(PAIR_URI_PREFIX) {
            return Err(PairUriError::Scheme);
        }
        let rest = &s[n..];
        let rest = rest.strip_prefix('/').unwrap_or(rest);
        let query = match rest.strip_prefix('?') {
            Some(q) => q,
            None if rest.is_empty() => "",
            None => return Err(PairUriError::Scheme),
        };
        let mut one: Vec<(&str, String)> = Vec::new();
        let mut addrs = Vec::new();
        let mut ws = Vec::new();
        for part in query.split('&').filter(|p| !p.is_empty()) {
            let (k, v) = part.split_once('=').unwrap_or((part, ""));
            let key = match k {
                "v" => "v",
                "ticket" => "ticket",
                "code" => "code",
                "mode" => "mode",
                "name" => "name",
                "expires" => "expires",
                "lite" => "lite",
                "host" => "host",
                "addr" => "addr",
                "ws" => "ws",
                _ => continue,
            };
            let v = decode_component(v).ok_or(PairUriError::Invalid(key))?;
            match key {
                "addr" => addrs.push(v),
                "ws" => ws.push(v),
                _ if one.iter().any(|(k, _)| *k == key) => {}
                _ => one.push((key, v)),
            }
        }
        let get = |k: &str| {
            one.iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.as_str())
                .filter(|v| !v.is_empty())
        };
        let v: u32 = get("v")
            .ok_or(PairUriError::NoVersion)?
            .parse()
            .map_err(|_| PairUriError::NoVersion)?;
        if v > PAIR_URI_VERSION {
            return Err(PairUriError::Version(v));
        }
        if v == 0 {
            return Err(PairUriError::NoVersion);
        }
        let code = get("code")
            .ok_or(PairUriError::Missing("code"))?
            .to_string();
        let mode = match get("mode") {
            Some(m) => Some(m.parse().map_err(|_| PairUriError::Invalid("mode"))?),
            None => None,
        };
        let expires = match get("expires") {
            Some(e) => Some(e.parse().map_err(|_| PairUriError::Invalid("expires"))?),
            None => None,
        };
        let name = get("name").map(ToString::to_string);
        addrs.retain(|a: &String| !a.is_empty());
        ws.retain(|a: &String| !a.is_empty());
        let target = if get("lite") == Some("1") {
            let host = get("host").ok_or(PairUriError::Missing("host"))?;
            if host.len() != 64 || !host.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(PairUriError::Invalid("host"));
            }
            if addrs.is_empty() && ws.is_empty() {
                return Err(PairUriError::Missing("addr"));
            }
            PairTarget::Lite {
                host: host.to_ascii_lowercase(),
                addrs,
                ws,
            }
        } else {
            let ticket = get("ticket").ok_or(PairUriError::Missing("ticket"))?;
            PairTarget::Iroh {
                ticket: ticket.to_string(),
                addrs,
                ws,
            }
        };
        Ok(PairUri {
            target,
            code,
            mode,
            name,
            expires,
        })
    }

    /// The URI text, parameters in the order of `docs/protocol.md`.
    pub fn to_uri(&self) -> String {
        let mut s = String::from(PAIR_URI_PREFIX);
        s.push_str("?v=1");
        let put = |s: &mut String, k: &str, v: &str| {
            s.push('&');
            s.push_str(k);
            s.push('=');
            encode_component(v, s);
        };
        match &self.target {
            PairTarget::Iroh { ticket, addrs, ws } => {
                put(&mut s, "ticket", ticket);
                for a in addrs {
                    put(&mut s, "addr", a);
                }
                for w in ws {
                    put(&mut s, "ws", w);
                }
            }
            PairTarget::Lite { host, addrs, ws } => {
                s.push_str("&lite=1");
                put(&mut s, "host", host);
                for a in addrs {
                    put(&mut s, "addr", a);
                }
                for w in ws {
                    put(&mut s, "ws", w);
                }
            }
        }
        put(&mut s, "code", &self.code);
        if let Some(m) = self.mode {
            put(&mut s, "mode", m.as_str());
        }
        if let Some(n) = &self.name {
            put(&mut s, "name", n);
        }
        if let Some(e) = self.expires {
            put(&mut s, "expires", &e.to_string());
        }
        s
    }
}

impl fmt::Display for PairUri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_uri())
    }
}

impl core::str::FromStr for PairUri {
    type Err = PairUriError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        PairUri::parse(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    const HOST: &str = "8a1f0d6c3b2e4f5a6b7c8d9e0f1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c";

    #[test]
    fn round_trips_both_kinds() {
        let iroh = PairUri {
            target: PairTarget::Iroh {
                ticket: "jgt1abc".into(),
                addrs: vec![],
                ws: vec![],
            },
            code: "ABCD-EFGH".into(),
            mode: Some(Mode::Control),
            name: Some("my box & co".into()),
            expires: Some(1767225600),
        };
        let t = iroh.to_uri();
        assert_eq!(
            t,
            "jonggrang://pair?v=1&ticket=jgt1abc&code=ABCD-EFGH&mode=control&name=my%20box%20%26%20co&expires=1767225600"
        );
        assert_eq!(PairUri::parse(&t).unwrap(), iroh);
        let lite = PairUri {
            target: PairTarget::Lite {
                host: HOST.into(),
                addrs: vec!["192.168.1.5:7394".into(), "[fe80::1]:7394".into()],
                ws: vec!["ws://192.168.1.5:7394/jonggrang-lite/1".into()],
            },
            code: "ABCD-EFGH".into(),
            mode: None,
            name: None,
            expires: None,
        };
        let t = lite.to_uri();
        assert!(t.contains("&addr=%5Bfe80::1%5D:7394"), "{t}");
        assert_eq!(PairUri::parse(&t).unwrap(), lite);
    }

    #[test]
    fn checks_version_scheme_and_required_params() {
        let p = |s: &str| PairUri::parse(s);
        assert_eq!(p("https://pair?v=1"), Err(PairUriError::Scheme));
        assert_eq!(p("jonggrang://pairx?v=1"), Err(PairUriError::Scheme));
        assert_eq!(
            p("jonggrang://pair?code=A&ticket=t"),
            Err(PairUriError::NoVersion)
        );
        assert_eq!(
            p("jonggrang://pair?v=2&code=A&ticket=t"),
            Err(PairUriError::Version(2))
        );
        assert_eq!(
            p("jonggrang://pair?v=1&ticket=t"),
            Err(PairUriError::Missing("code"))
        );
        assert_eq!(
            p("jonggrang://pair?v=1&code=A"),
            Err(PairUriError::Missing("ticket"))
        );
        assert_eq!(
            p(&alloc::format!(
                "jonggrang://pair?v=1&lite=1&host={HOST}&code=A"
            )),
            Err(PairUriError::Missing("addr"))
        );
        assert_eq!(
            p("jonggrang://pair?v=1&lite=1&host=abc&addr=x:1&code=A"),
            Err(PairUriError::Invalid("host"))
        );
        assert_eq!(
            p("jonggrang://pair?v=1&ticket=%zz&code=A"),
            Err(PairUriError::Invalid("ticket"))
        );
        let ok = p(" JONGGRANG://PAIR/?v=1&ticket=t&code=A&x=y&ticket=u#frag ").unwrap();
        assert_eq!(
            ok.target,
            PairTarget::Iroh {
                ticket: "t".into(),
                addrs: vec![],
                ws: vec![]
            }
        );
    }

    #[test]
    fn an_iroh_uri_carries_lite_addresses() {
        let u = PairUri {
            target: PairTarget::Iroh {
                ticket: "jgt1abc".into(),
                addrs: vec!["192.168.1.5:7394".into()],
                ws: vec!["ws://192.168.1.5:7394/jonggrang-lite/1".into()],
            },
            code: "ABCD-EFGH".into(),
            mode: None,
            name: None,
            expires: None,
        };
        let t = u.to_uri();
        assert_eq!(
            t,
            "jonggrang://pair?v=1&ticket=jgt1abc&addr=192.168.1.5:7394&ws=ws://192.168.1.5:7394/jonggrang-lite/1&code=ABCD-EFGH"
        );
        assert_eq!(PairUri::parse(&t).unwrap(), u);
        // Empty addresses are dropped; without lite=1 it stays an iroh URI.
        let p = PairUri::parse("jonggrang://pair?v=1&ticket=t&addr=&code=A").unwrap();
        assert_eq!(
            p.target,
            PairTarget::Iroh {
                ticket: "t".into(),
                addrs: vec![],
                ws: vec![]
            }
        );
    }
}
