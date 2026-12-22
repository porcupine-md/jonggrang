//! Lease globs: normalisation, matching and conservative overlap detection.

use globset::{Glob, GlobBuilder, GlobMatcher};
use jg_proto::{Error, Result};

const META: &[char] = &['*', '?', '[', '{', '\\'];

/// Normalise a root-relative path or glob: strips leading `./` (repeatedly)
/// and collapses duplicate `/`.
pub fn normalize(p: &str) -> String {
    let mut s = p.trim();
    while let Some(rest) = s.strip_prefix("./") {
        s = rest;
    }
    let mut out = String::with_capacity(s.len());
    let mut prev_slash = false;
    for c in s.chars() {
        if c == '/' {
            if prev_slash {
                continue;
            }
            prev_slash = true;
        } else {
            prev_slash = false;
        }
        out.push(c);
    }
    out
}

fn build(glob: &str) -> Result<Glob> {
    GlobBuilder::new(glob)
        .literal_separator(true)
        .build()
        .map_err(|e| Error::Invalid(format!("bad glob `{glob}`: {e}")))
}

/// Check a glob compiles.
pub fn validate(glob: &str) -> Result<()> {
    if glob.trim().is_empty() {
        return Err(Error::Invalid("empty glob".into()));
    }
    build(&normalize(glob)).map(|_| ())
}

/// Compile a glob into a matcher (`*` does not cross `/`; `**` does).
pub fn matcher(glob: &str) -> Result<GlobMatcher> {
    Ok(build(&normalize(glob))?.compile_matcher())
}

/// Does `glob` match the root-relative `path`?
pub fn matches(glob: &str, path: &str) -> bool {
    match matcher(glob) {
        Ok(m) => m.is_match(normalize(path)),
        Err(_) => false,
    }
}

/// The literal directory part of a glob: for a glob with metacharacters, the
/// text before the first one, cut back to the last `/`; for a fully literal
/// glob, the whole path. No trailing `/`.
fn literal_base(glob: &str) -> &str {
    match glob.find(META) {
        None => glob.trim_end_matches('/'),
        Some(i) => match glob[..i].rfind('/') {
            Some(j) => &glob[..j],
            None => "",
        },
    }
}

/// `a` is a prefix of `b` on path-segment boundaries ("" is a prefix of all).
fn seg_prefix(a: &str, b: &str) -> bool {
    a.is_empty() || a == b || (b.starts_with(a) && b.as_bytes().get(a.len()) == Some(&b'/'))
}

/// Could some path be matched by both globs? Conservative: false positives
/// are possible, false negatives are not.
pub fn overlap(a: &str, b: &str) -> bool {
    let (a, b) = (normalize(a), normalize(b));
    if a == b {
        return true;
    }
    // A `{a/b,c}` alternation can hide a `/`, so splitting on `/` is unsafe:
    // fall back to comparing the literal directory parts.
    let segs_overlap = if a.contains('{') || b.contains('{') {
        let (ba, bb) = (literal_base(&a), literal_base(&b));
        seg_prefix(ba, bb) || seg_prefix(bb, ba)
    } else {
        segments_overlap(&segments(&a), &segments(&b))
    };
    // Belt and braces: either glob matching the other's literal text.
    segs_overlap || matches(&a, &b) || matches(&b, &a)
}

/// Split a glob into `/` segments. A fully literal glob also covers
/// everything below it (a lease on `src/api` covers `src/api/x.rs`), so it
/// gets a trailing `**`.
fn segments(glob: &str) -> Vec<&str> {
    let mut v: Vec<&str> = glob
        .trim_end_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    if !glob.contains(META) {
        v.push("**");
    }
    v
}

/// Could the two segment lists match the same path? A `**` matches anything
/// from there on; other segments must be able to name the same entry.
fn segments_overlap(a: &[&str], b: &[&str]) -> bool {
    match (a.split_first(), b.split_first()) {
        (None, None) => true,
        (Some((&"**", _)), _) | (_, Some((&"**", _))) => true,
        (Some((x, ra)), Some((y, rb))) => segment_compatible(x, y) && segments_overlap(ra, rb),
        _ => false,
    }
}

/// Could one name match both segments (neither is `**`)? Literal segments
/// must be equal; otherwise the literal text before the first metacharacter
/// of each must be a prefix of the other's. Conservative beyond that.
fn segment_compatible(x: &str, y: &str) -> bool {
    let (px, lx) = lit_prefix(x);
    let (py, ly) = lit_prefix(y);
    if lx && ly {
        return x == y;
    }
    px.starts_with(py) || py.starts_with(px)
}

/// The text before the first metacharacter, and whether that is all of it.
fn lit_prefix(seg: &str) -> (&str, bool) {
    match seg.find(META) {
        None => (seg, true),
        Some(i) => (&seg[..i], false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlap_cases() {
        assert!(overlap("src/api/**", "src/api/x.rs"));
        assert!(overlap("src/api/x.rs", "src/api/**"));
        assert!(!overlap("src/api/**", "src/ui/**"));
        assert!(overlap("src/**", "src/ui/deep/x.rs"));
        assert!(overlap("src/**", "src/api/**"));
        assert!(overlap("README.md", "README.md"));
        assert!(overlap("./README.md", "README.md"));
        assert!(!overlap("README.md", "README.txt"));
        assert!(overlap("**/*.rs", "docs/x.md")); // conservative
        assert!(overlap("*.md", "README.md"));
        assert!(!overlap("docs/*.md", "src/**"));
        assert!(!overlap("src/api", "src/apis/x.rs"));
        assert!(overlap("src/api", "src/api/x.rs")); // literal dir treated as dir
        assert!(!overlap("src/a*.rs", "src/b*.rs")); // prefixes a / b differ
        assert!(overlap("src/a*.rs", "src/ab*.rs"));
        assert!(!overlap(
            "crates/jg-hook/tests/codex*.rs",
            "crates/jg-hook/tests/policies.rs"
        ));
        assert!(!overlap(
            "crates/jg-hook/assets/codex*",
            "crates/jg-hook/assets/opencode*"
        ));
        assert!(overlap(
            "crates/jg-hook/tests/codex*.rs",
            "crates/jg-hook/tests/codex_x.rs"
        ));
        assert!(overlap("src/**", "src/x/codex*.rs"));
        assert!(overlap("src/**/*.rs", "src/a/b/c.rs"));
        assert!(overlap("*.rs", "main.rs"));
        assert!(!overlap("*.md", "docs/x.md")); // `*` does not cross `/`
        assert!(overlap("src/api", "src/api/*"));
        assert!(overlap("src/api", "src/a*"));
        assert!(!overlap("src/api", "src/b*"));
        assert!(overlap("src/{a,b}/x.rs", "src/a/x.rs"));
        assert!(overlap("src/{a,b}/**", "src/c/x"));
        assert!(!overlap("test/todos/**", "src/todos/**"));
        assert!(overlap("src/ap*/x.rs", "src/api/x.rs"));
        assert!(!overlap("src/api/**", "src/api2/**"));
    }

    #[test]
    fn matching() {
        assert!(matches("src/api/**", "src/api/x.rs"));
        assert!(matches("src/api/**", "./src/api/a/b.rs"));
        assert!(!matches("src/*.rs", "src/a/b.rs"));
        assert!(matches("README.md", "README.md"));
        assert!(!matches("src/api/**", "src/ui/x.rs"));
    }

    #[test]
    fn normalizing() {
        assert_eq!(normalize("./././a//b"), "a/b");
        assert!(validate("src/[").is_err());
        assert!(validate("").is_err());
    }
}
