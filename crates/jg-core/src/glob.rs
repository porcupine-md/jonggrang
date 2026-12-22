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
    let (ba, bb) = (literal_base(&a), literal_base(&b));
    if seg_prefix(ba, bb) || seg_prefix(bb, ba) {
        return true;
    }
    // Belt and braces: either glob matching the other's literal text.
    matches(&a, &b) || matches(&b, &a)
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
        assert!(overlap("src/a*.rs", "src/b*.rs")); // false positive is fine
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
