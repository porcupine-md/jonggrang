//! Binding tables: the keys each viewer screen takes, with the label the
//! hint bar and the help screen show. The bar and help are generated from
//! these tables, and tests send every listed key to the real handler, so a
//! hint cannot name a key that does nothing.
use crate::hints::Hint;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// One key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum K {
    Ch(char),
    Ctrl(char),
    Code(KeyCode),
}

impl K {
    pub fn event(self) -> KeyEvent {
        match self {
            K::Ch(c) => KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE),
            K::Ctrl(c) => KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL),
            K::Code(c) => KeyEvent::new(c, KeyModifiers::NONE),
        }
    }
}

pub const ENTER: K = K::Code(KeyCode::Enter);
pub const ESC: K = K::Code(KeyCode::Esc);
pub const TAB: K = K::Code(KeyCode::Tab);
pub const UP: K = K::Code(KeyCode::Up);
pub const DOWN: K = K::Code(KeyCode::Down);
pub const LEFT: K = K::Code(KeyCode::Left);
pub const RIGHT: K = K::Code(KeyCode::Right);
pub const PGUP: K = K::Code(KeyCode::PageUp);
pub const PGDN: K = K::Code(KeyCode::PageDown);
pub const SPACE: K = K::Ch(' ');

/// A binding: its keys, the label of the keys, a long and a short text.
/// `bar`: shown in the hint bar (else only in help); `review`: only when
/// the diff view can send review comments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bind {
    pub keys: &'static [K],
    pub label: &'static str,
    pub long: &'static str,
    pub short: &'static str,
    pub bar: bool,
    pub review: bool,
}

/// A binding shown in the hint bar.
pub const fn b(
    keys: &'static [K],
    label: &'static str,
    long: &'static str,
    short: &'static str,
) -> Bind {
    Bind {
        keys,
        label,
        long,
        short,
        bar: true,
        review: false,
    }
}

/// A binding listed in help only.
pub const fn h(keys: &'static [K], label: &'static str, long: &'static str) -> Bind {
    Bind {
        keys,
        label,
        long,
        short: long,
        bar: false,
        review: false,
    }
}

/// A hint-bar binding that needs review on (`v` select lines).
pub const fn r(
    keys: &'static [K],
    label: &'static str,
    long: &'static str,
    short: &'static str,
) -> Bind {
    Bind {
        keys,
        label,
        long,
        short,
        bar: true,
        review: true,
    }
}

/// The hint bar of `t`: its `bar` bindings (review ones only with review).
pub fn bar(t: &[Bind], review: bool) -> Vec<Hint> {
    t.iter()
        .filter(|x| x.bar && (review || !x.review))
        .map(|x| (x.label, x.long, x.short))
        .collect()
}

/// The help screen: `(section title, tables)` in, `(title, [(label,
/// text)])` out. The first section holds the keys that work everywhere. A
/// binding whose keys that section, or an earlier binding of its own
/// section, already covers is left out: a key is explained once per screen
/// kind, since `n` or `⏎` mean different things in a file and in a diff.
pub fn help(
    sections: &[(&'static str, &[&[Bind]])],
) -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    let mut global: Vec<K> = vec![];
    let mut out = vec![];
    for (i, (title, tables)) in sections.iter().enumerate() {
        let mut seen = global.clone();
        let mut lines = vec![];
        for x in tables.iter().flat_map(|t| t.iter()) {
            if !x.keys.is_empty() && x.keys.iter().all(|k| seen.contains(k)) {
                continue;
            }
            seen.extend_from_slice(x.keys);
            lines.push((x.label, x.long));
        }
        if i == 0 {
            global = seen;
        }
        if !lines.is_empty() {
            out.push((*title, lines));
        }
    }
    out
}

/// Every key event a table lists.
pub fn events(t: &[Bind]) -> Vec<(KeyEvent, &'static str)> {
    t.iter()
        .flat_map(|x| x.keys.iter().map(move |k| (k.event(), x.label)))
        .collect()
}
