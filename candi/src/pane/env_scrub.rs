//! Removing inherited environment variables from new panes and agents.
//!
//! jonggrang starts agent panes with secret-looking variables removed. A pane
//! inherits the server's environment, so removal is by *pattern*: a name glob
//! (`*` matches any run, case-sensitive) like `*TOKEN*` or `AWS_*`, minus
//! `keep` patterns (the API keys the agent itself signs in with).
//!
//! Pane creation carries them in its `env` map under two reserved keys that
//! no real variable can have (`=` is not allowed in env names):
//! [`REMOVE_KEY`] and [`KEEP_KEY`], each a space-separated pattern list.
//! `agent.start` takes them as `env_remove` / `env_keep` and runs the agent
//! through [`wrap_argv`], which unsets matching names in the shell right before
//! `exec`, so variables the pane's shell rc files export are removed too.

/// Reserved `env` key: space-separated patterns of variables to remove.
pub(crate) const REMOVE_KEY: &str = "=remove";
/// Reserved `env` key: space-separated patterns of variables to keep anyway.
pub(crate) const KEEP_KEY: &str = "=keep";

/// A pattern is a variable-name glob: letters, digits, `_` and `*`, with at
/// least one non-`*` character (a bare `*` would remove everything). The
/// charset also makes a pattern safe to splice into a shell `case`.
pub(crate) fn valid_pattern(p: &str) -> bool {
    !p.is_empty()
        && p.bytes().any(|b| b != b'*')
        && p.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'*')
}

/// Does `name` match glob `pattern`?
pub(crate) fn glob_match(pattern: &str, name: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == name;
    }
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if name.len() < first.len() + last.len() || !name.starts_with(first) || !name.ends_with(last) {
        return false;
    }
    let mut rest = &name[first.len()..name.len() - last.len()];
    for mid in &parts[1..parts.len() - 1] {
        match rest.find(mid) {
            Some(i) => rest = &rest[i + mid.len()..],
            None => return false,
        }
    }
    true
}

/// Remove and keep patterns.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct EnvScrub {
    pub(crate) remove: Vec<String>,
    pub(crate) keep: Vec<String>,
}

impl EnvScrub {
    pub(crate) fn new(remove: Vec<String>, keep: Vec<String>) -> Result<Self, String> {
        if let Some(bad) = remove.iter().chain(&keep).find(|p| !valid_pattern(p)) {
            return Err(format!(
                "invalid env pattern {bad:?}: use letters, digits, '_' and '*' wildcards"
            ));
        }
        Ok(Self { remove, keep })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.remove.is_empty()
    }

    /// Should variable `name` be removed?
    pub(crate) fn removes(&self, name: &str) -> bool {
        self.remove.iter().any(|p| glob_match(p, name))
            && !self.keep.iter().any(|p| glob_match(p, name))
    }

    /// Split the reserved keys out of a launch env: the remaining entries and
    /// the patterns. Invalid patterns are dropped (the API rejects them first).
    pub(crate) fn split_extra(extra: Vec<(String, String)>) -> (Vec<(String, String)>, Self) {
        let mut scrub = Self::default();
        let mut rest = Vec::with_capacity(extra.len());
        for (k, v) in extra {
            let list = match k.as_str() {
                REMOVE_KEY => &mut scrub.remove,
                KEEP_KEY => &mut scrub.keep,
                _ => {
                    rest.push((k, v));
                    continue;
                }
            };
            list.extend(
                v.split_whitespace()
                    .filter(|p| valid_pattern(p))
                    .map(str::to_string),
            );
        }
        (rest, scrub)
    }

    /// Check the reserved keys of an API `env` map. Errors name the key.
    pub(crate) fn validate_reserved(key: &str, value: &str) -> Result<(), String> {
        match value.split_whitespace().find(|p| !valid_pattern(p)) {
            Some(bad) => Err(format!(
                "env {key}: invalid pattern {bad:?}: use letters, digits, '_' and '*' wildcards"
            )),
            None => Ok(()),
        }
    }

    /// POSIX `sh` script that unsets every variable matching `remove` and no
    /// `keep` pattern, then `exec "$@"`. Names come from awk's ENVIRON (exact
    /// keys, unlike parsing `env` output); names that are not shell
    /// identifiers are skipped (they cannot be unset there, and `unset` of a
    /// bad name would abort the script). `set -f` keeps `*` in a name from
    /// globbing. Patterns are [`valid_pattern`]: safe inside `case`.
    pub(crate) fn sh_script(&self) -> String {
        let mut s = String::from(
            "set -f; for v in $(awk 'BEGIN{for(k in ENVIRON)print k}'); do \
             case $v in ''|[0-9]*|*[!A-Za-z0-9_]*) continue;; esac; ",
        );
        if !self.keep.is_empty() {
            s.push_str(&format!(
                "case $v in {}) continue;; esac; ",
                self.keep.join("|")
            ));
        }
        s.push_str(&format!(
            "case $v in {}) unset \"$v\";; esac; done; set +f; exec \"$@\"",
            self.remove.join("|")
        ));
        s
    }

    /// `argv` run through [`Self::sh_script`]: `sh -c <script> sh argv...`.
    /// Unchanged when there is nothing to remove.
    pub(crate) fn wrap_argv(&self, argv: Vec<String>) -> Vec<String> {
        if self.is_empty() {
            return argv;
        }
        let mut out = vec![
            "sh".to_string(),
            "-c".to_string(),
            self.sh_script(),
            "sh".to_string(),
        ];
        out.extend(argv);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scrub(remove: &[&str], keep: &[&str]) -> EnvScrub {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect();
        EnvScrub::new(v(remove), v(keep)).unwrap()
    }

    #[test]
    fn patterns_and_globs() {
        for p in ["*TOKEN*", "AWS_*", "*_KEY", "DATABASE_URL", "A*B*C"] {
            assert!(valid_pattern(p), "{p}");
        }
        for p in ["", "*", "**", "A B", "A;B", "A)B", "$X", "a-b"] {
            assert!(!valid_pattern(p), "{p}");
        }
        assert!(glob_match("*TOKEN*", "GITHUB_TOKEN"));
        assert!(glob_match("*TOKEN*", "TOKEN"));
        assert!(glob_match("AWS_*", "AWS_REGION"));
        assert!(!glob_match("AWS_*", "MY_AWS_X"));
        assert!(glob_match("A*B*C", "AxBxxC"));
        assert!(!glob_match("A*B*C", "AxC"));
        assert!(glob_match("X", "X") && !glob_match("X", "XY"));
        assert!(!glob_match("AB*BA", "ABA"));
        assert!(EnvScrub::new(vec!["*".into()], vec![]).is_err());
    }

    #[test]
    fn removes_unless_kept_and_splits_reserved_keys() {
        let s = scrub(&["*TOKEN*", "*_KEY"], &["ANTHROPIC_*"]);
        assert!(s.removes("GITHUB_TOKEN") && s.removes("STRIPE_KEY"));
        assert!(!s.removes("ANTHROPIC_API_KEY") && !s.removes("HOME"));
        let (rest, got) = EnvScrub::split_extra(vec![
            ("A".into(), "1".into()),
            (REMOVE_KEY.into(), "*TOKEN* *_KEY bad;x".into()),
            (KEEP_KEY.into(), "ANTHROPIC_*".into()),
        ]);
        assert_eq!(rest, vec![("A".to_string(), "1".to_string())]);
        assert_eq!(got, s);
        assert!(EnvScrub::validate_reserved(REMOVE_KEY, "A* B").is_ok());
        assert!(EnvScrub::validate_reserved(REMOVE_KEY, "A* $(x)").is_err());
    }

    /// The wrapper really unsets: run it with sh and print what survives.
    #[cfg(unix)]
    #[test]
    fn wrapper_unsets_matching_names_before_exec() {
        let s = scrub(&["*TOKEN*", "*_KEY"], &["ANTHROPIC_API_KEY"]);
        let argv = s.wrap_argv(vec![
            "sh".into(),
            "-c".into(),
            "echo \"t=${GITHUB_TOKEN-unset} k=${STRIPE_KEY-unset} a=${ANTHROPIC_API_KEY-unset} \
             h=${PLAIN-unset} arg=$1\""
                .into(),
            "x".into(),
            "one *".into(),
        ]);
        assert_eq!(argv[0], "sh");
        let out = std::process::Command::new(&argv[0])
            .args(&argv[1..])
            .env("GITHUB_TOKEN", "t")
            .env("STRIPE_KEY", "k")
            .env("ANTHROPIC_API_KEY", "a")
            .env("PLAIN", "p")
            .output()
            .expect("run sh");
        let text = String::from_utf8_lossy(&out.stdout);
        assert_eq!(text.trim(), "t=unset k=unset a=a h=p arg=one *", "{out:?}");
        // Nothing to remove: no wrapper.
        let plain = vec!["claude".to_string()];
        assert_eq!(EnvScrub::default().wrap_argv(plain.clone()), plain);
    }
}
