//! Pre-accept Claude Code's "Trust this folder?" dialog for the project
//! root, in full automation (no `--ask`): Claude remembers trust per folder
//! as `projects["<abs path>"].hasTrustDialogAccepted` in its global config
//! (`$CLAUDE_CONFIG_DIR/.claude.json`, else `~/.claude.json`). The dialog
//! answer in `orchestrate::settle` stays as the fallback.
//!
//! The file is Claude's, and running Claude processes rewrite it all the
//! time, so it is edited with care: only when the flag is missing, as a
//! text splice (every other byte kept as it was; the workspace's serde_json
//! does not keep key order, so a parse and re-serialise would reorder the
//! whole file), checked by parsing the result, and written atomically
//! (temp file in the same folder, same mode, rename). A missing or
//! unparsable file is left alone.

use serde_json::Value;
use std::path::{Path, PathBuf};

/// What [`ensure_trusted`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The flag was added (or set from false to true).
    Added,
    /// The folder or one of its parents is trusted already: untouched.
    AlreadyTrusted,
    /// No config file: untouched (Claude asks, the dialog answer handles it).
    NoConfig,
}

/// Claude's global config file: `$CLAUDE_CONFIG_DIR/.claude.json`, else
/// `~/.claude.json`.
pub fn config_path(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    if let Some(dir) = env("CLAUDE_CONFIG_DIR").filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(dir).join(".claude.json"));
    }
    let home = env("HOME").filter(|s| !s.is_empty())?;
    Some(PathBuf::from(home).join(".claude.json"))
}

/// Pre-trust only for a claude agent in full automation (`yolo`: `up`
/// without `--ask`, `agent add`, `agent restart`); with `--ask` the human
/// answers the dialog.
pub fn should_pre_trust(kind: &str, yolo: bool) -> bool {
    kind == "claude" && yolo
}

/// Before an agent of `kind` starts: [`pre_trust`] `root` when
/// [`should_pre_trust`]. Reports what it did on stderr; never fails.
pub fn before_launch(kind: &str, yolo: bool, root: &Path) {
    if should_pre_trust(kind, yolo) {
        pre_trust(root);
    }
}

/// [`before_launch`] with the config file given.
#[cfg(test)]
fn before_launch_at(config: &Path, kind: &str, yolo: bool, root: &Path) {
    if should_pre_trust(kind, yolo) {
        pre_trust_at(config, root);
    }
}

/// Pre-trust `root` in Claude's config (see the module docs). Reports a
/// change or a problem on stderr; never fails the launch.
pub fn pre_trust(root: &Path) {
    let env = |k: &str| std::env::var(k).ok();
    if let Some(config) = config_path(&env) {
        pre_trust_at(&config, root);
    }
}

/// [`pre_trust`] with the config file given.
fn pre_trust_at(config: &Path, root: &Path) {
    match ensure_trusted(config, root) {
        Ok(Outcome::Added) => eprintln!(
            "  {} Claude Code: trusted {} in {} (`up --ask` leaves that to you)",
            crate::style::dim("·"),
            canonical(root).display(),
            config.display()
        ),
        Ok(_) => {}
        Err(e) => eprintln!(
            "  {} Claude Code: could not pre-trust {} ({e:#}); its trust dialog is answered instead",
            crate::style::yellow("!"),
            root.display()
        ),
    }
}

/// `root` as Claude sees it: the real path (macOS `/var` is
/// `/private/var`, symlinks resolved); as given when it cannot be resolved.
fn canonical(root: &Path) -> PathBuf {
    std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf())
}

/// Make `config` say `root` is trusted, when neither it nor a parent is.
/// An unparsable file is an error and stays untouched.
pub fn ensure_trusted(config: &Path, root: &Path) -> anyhow::Result<Outcome> {
    use anyhow::Context;
    let text = match std::fs::read_to_string(config) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Outcome::NoConfig),
        Err(e) => return Err(e).with_context(|| format!("read {}", config.display())),
    };
    let parsed: Value = serde_json::from_str(&text)
        .with_context(|| format!("{} is not valid JSON", config.display()))?;
    anyhow::ensure!(
        parsed.is_object(),
        "{} is not a JSON object",
        config.display()
    );
    let root = canonical(root);
    let key = root.to_string_lossy().to_string();
    if trusted(&parsed, &root) {
        return Ok(Outcome::AlreadyTrusted);
    }
    let new = splice_trust(&text, &key).context("cannot edit the file's JSON")?;
    // Never write what does not parse, or lost a key, or still is not trusted.
    let check: Value = serde_json::from_str(&new).context("edit produced invalid JSON")?;
    let keys = |v: &Value| v.as_object().map(|o| o.len()).unwrap_or(0);
    anyhow::ensure!(
        check["projects"][&key]["hasTrustDialogAccepted"] == Value::Bool(true)
            && keys(&check) >= keys(&parsed)
            && keys(&check["projects"]) >= keys(&parsed["projects"]),
        "edit check failed"
    );
    write_atomic(config, &new)?;
    Ok(Outcome::Added)
}

/// `root` or a parent folder has `hasTrustDialogAccepted: true`.
fn trusted(config: &Value, root: &Path) -> bool {
    root.ancestors().any(|p| {
        config["projects"][p.to_string_lossy().as_ref()]["hasTrustDialogAccepted"]
            == Value::Bool(true)
    })
}

/// Write `text` to `path` through a temp file in the same folder and a
/// rename, keeping the file's mode. A symlinked config is written at its
/// target, so the link stays.
fn write_atomic(path: &Path, text: &str) -> anyhow::Result<()> {
    use anyhow::Context;
    use std::io::Write;
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mode = std::fs::metadata(&target)?.permissions();
    let dir = target.parent().context("config has no folder")?;
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| ".claude.json".into());
    let tmp = dir.join(format!(".{name}.jonggrang-{}.tmp", std::process::id()));
    let res = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.set_permissions(mode)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, &target)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res.with_context(|| format!("write {}", target.display()))
}

/// `text` (a JSON object) with `projects[key].hasTrustDialogAccepted` set
/// to true, by inserting or replacing only that piece of text.
fn splice_trust(text: &str, key: &str) -> Option<String> {
    let b = text.as_bytes();
    let top = skip_ws(b, 0);
    let flag = "\"hasTrustDialogAccepted\": true";
    let quoted = serde_json::to_string(key).ok()?;
    let (members, close) = object_members(b, top)?;
    let Some(projects) = members
        .iter()
        .find(|m| m.key(text).as_deref() == Some("projects"))
    else {
        let entry = format!("\"projects\": {{{quoted}: {{{flag}}}}}");
        return Some(insert_member(text, &members, close, &entry));
    };
    if b[projects.val.0] != b'{' {
        return None;
    }
    let (entries, pclose) = object_members(b, projects.val.0)?;
    let Some(entry) = entries.iter().find(|m| m.key(text).as_deref() == Some(key)) else {
        let entry = format!("{quoted}: {{{flag}}}");
        return Some(insert_member(text, &entries, pclose, &entry));
    };
    if b[entry.val.0] != b'{' {
        return None;
    }
    let (fields, eclose) = object_members(b, entry.val.0)?;
    match fields
        .iter()
        .find(|m| m.key(text).as_deref() == Some("hasTrustDialogAccepted"))
    {
        Some(f) => Some(format!("{}true{}", &text[..f.val.0], &text[f.val.1..])),
        None => Some(insert_member(text, &fields, eclose, flag)),
    }
}

/// One `"key": value` of an object: byte spans of the key (quotes
/// included) and the value.
struct Member {
    key: (usize, usize),
    val: (usize, usize),
}

impl Member {
    /// The decoded key.
    fn key(&self, text: &str) -> Option<String> {
        serde_json::from_str(&text[self.key.0..self.key.1]).ok()
    }
}

/// Insert `member` as the last member of the object closing at `close`,
/// indented like the existing last member.
fn insert_member(text: &str, members: &[Member], close: usize, member: &str) -> String {
    match members.last() {
        Some(last) => {
            // The whitespace between the separator before the last key and
            // the key itself: newline plus indentation in a pretty file.
            let before = &text[..last.key.0];
            let indent_start = before
                .rfind([',', '{'])
                .map(|i| i + 1)
                .unwrap_or(last.key.0);
            let indent = &text[indent_start..last.key.0];
            format!(
                "{},{indent}{member}{}",
                &text[..last.val.1],
                &text[last.val.1..]
            )
        }
        None => format!("{}{member}{}", &text[..close], &text[close..]),
    }
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// End (exclusive) of the string starting at the quote `b[i]`.
fn string_end(b: &[u8], i: usize) -> Option<usize> {
    let mut j = i + 1;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 2,
            b'"' => return Some(j + 1),
            _ => j += 1,
        }
    }
    None
}

/// End (exclusive) of the JSON value starting at `b[i]`.
fn value_end(b: &[u8], i: usize) -> Option<usize> {
    match *b.get(i)? {
        b'"' => string_end(b, i),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut j = i;
            while j < b.len() {
                match b[j] {
                    b'"' => {
                        j = string_end(b, j)?;
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(j + 1);
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            None
        }
        _ => {
            let mut j = i;
            while j < b.len() && !matches!(b[j], b',' | b'}' | b']') && !b[j].is_ascii_whitespace()
            {
                j += 1;
            }
            (j > i).then_some(j)
        }
    }
}

/// The members of the object starting at `b[open]` (`{`), and the index of
/// its closing `}`.
fn object_members(b: &[u8], open: usize) -> Option<(Vec<Member>, usize)> {
    if b.get(open) != Some(&b'{') {
        return None;
    }
    let mut out = Vec::new();
    let mut i = skip_ws(b, open + 1);
    if b.get(i) == Some(&b'}') {
        return Some((out, i));
    }
    loop {
        if b.get(i) != Some(&b'"') {
            return None;
        }
        let kend = string_end(b, i)?;
        let colon = skip_ws(b, kend);
        if b.get(colon) != Some(&b':') {
            return None;
        }
        let vstart = skip_ws(b, colon + 1);
        let vend = value_end(b, vstart)?;
        out.push(Member {
            key: (i, kend),
            val: (vstart, vend),
        });
        i = skip_ws(b, vend);
        match b.get(i)? {
            b',' => i = skip_ws(b, i + 1),
            b'}' => return Some((out, i)),
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(content: Option<&str>) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("proj");
        std::fs::create_dir(&root).unwrap();
        let root = std::fs::canonicalize(root).unwrap();
        let config = dir.path().join(".claude.json");
        if let Some(c) = content {
            std::fs::write(&config, c).unwrap();
        }
        (dir, root, config)
    }

    fn read(p: &Path) -> String {
        std::fs::read_to_string(p).unwrap()
    }

    fn flag(config: &Path, root: &Path) -> Value {
        let v: Value = serde_json::from_str(&read(config)).unwrap();
        v["projects"][root.to_str().unwrap()]["hasTrustDialogAccepted"].clone()
    }

    #[test]
    fn trust_key_added_and_other_keys_kept_byte_for_byte() {
        let original = "{\n  \"numStartups\": 12,\n  \"zeta\": {\"a\": [1, \"}\\\"\"]},\n  \"projects\": {\n    \"/elsewhere\": {\n      \"allowedTools\": [],\n      \"hasTrustDialogAccepted\": false\n    }\n  },\n  \"alpha\": true\n}\n";
        let (_d, root, config) = setup(Some(original));
        assert_eq!(ensure_trusted(&config, &root).unwrap(), Outcome::Added);
        assert_eq!(flag(&config, &root), Value::Bool(true));
        let new = read(&config);
        // Everything before and after the inserted member is unchanged:
        // key order (zeta before alpha) included.
        let entry = format!(
            ",\n    {}: {{\"hasTrustDialogAccepted\": true}}",
            serde_json::to_string(root.to_str().unwrap()).unwrap()
        );
        assert_eq!(
            new,
            original.replacen("\n    }\n  },", &format!("\n    }}{entry}\n  }},"), 1)
        );
        let v: Value = serde_json::from_str(&new).unwrap();
        assert_eq!(v["projects"]["/elsewhere"]["hasTrustDialogAccepted"], false);
    }

    #[test]
    fn trust_projects_created_and_existing_entry_completed() {
        let (_d, root, config) = setup(Some("{\"numStartups\": 1}"));
        assert_eq!(ensure_trusted(&config, &root).unwrap(), Outcome::Added);
        assert_eq!(flag(&config, &root), Value::Bool(true));
        let key = serde_json::to_string(root.to_str().unwrap()).unwrap();
        let (_d, root2, config2) = setup(None);
        let key2 = serde_json::to_string(root2.to_str().unwrap()).unwrap();
        std::fs::write(
            &config2,
            format!("{{\"projects\": {{{key2}: {{\"allowedTools\": [\"x\"]}}}}}}"),
        )
        .unwrap();
        assert_eq!(ensure_trusted(&config2, &root2).unwrap(), Outcome::Added);
        let v: Value = serde_json::from_str(&read(&config2)).unwrap();
        let e = &v["projects"][root2.to_str().unwrap()];
        assert_eq!(e["allowedTools"][0], "x");
        assert_eq!(e["hasTrustDialogAccepted"], true);
        // false is flipped in place.
        std::fs::write(
            &config,
            format!("{{\"projects\": {{{key}: {{\"hasTrustDialogAccepted\": false, \"b\": 1}}}}}}"),
        )
        .unwrap();
        assert_eq!(ensure_trusted(&config, &root).unwrap(), Outcome::Added);
        assert_eq!(
            read(&config),
            format!("{{\"projects\": {{{key}: {{\"hasTrustDialogAccepted\": true, \"b\": 1}}}}}}")
        );
    }

    #[test]
    fn trust_already_trusted_left_untouched() {
        let (_d, root, config) = setup(None);
        let key = serde_json::to_string(root.to_str().unwrap()).unwrap();
        let original = format!("{{\"projects\":{{{key}:{{\"hasTrustDialogAccepted\":true}}}}}}");
        std::fs::write(&config, &original).unwrap();
        assert_eq!(
            ensure_trusted(&config, &root).unwrap(),
            Outcome::AlreadyTrusted
        );
        assert_eq!(read(&config), original);
        // A trusted parent counts too.
        let parent = serde_json::to_string(root.parent().unwrap().to_str().unwrap()).unwrap();
        let original = format!("{{\"projects\":{{{parent}:{{\"hasTrustDialogAccepted\":true}}}}}}");
        std::fs::write(&config, &original).unwrap();
        assert_eq!(
            ensure_trusted(&config, &root).unwrap(),
            Outcome::AlreadyTrusted
        );
        assert_eq!(read(&config), original);
    }

    #[test]
    fn trust_unparsable_or_missing_file_untouched() {
        let (_d, root, config) = setup(Some("{\"projects\": {oops"));
        assert!(ensure_trusted(&config, &root).is_err());
        assert_eq!(read(&config), "{\"projects\": {oops");
        let (_d, root, config) = setup(Some("[1, 2]"));
        assert!(ensure_trusted(&config, &root).is_err());
        assert_eq!(read(&config), "[1, 2]");
        let (_d, root, config) = setup(None);
        assert_eq!(ensure_trusted(&config, &root).unwrap(), Outcome::NoConfig);
        assert!(!config.exists());
    }

    #[test]
    fn trust_ask_leaves_the_file_alone() {
        let (_d, root, config) = setup(Some("{}"));
        // With --ask (yolo false) nothing is written.
        before_launch_at(&config, "claude", false, &root);
        assert_eq!(read(&config), "{}");
        before_launch_at(&config, "pi", true, &root);
        assert_eq!(read(&config), "{}");
        before_launch_at(&config, "claude", true, &root);
        assert_eq!(flag(&config, &root), Value::Bool(true));
        assert!(!should_pre_trust("claude", false));
        assert!(should_pre_trust("claude", true));
        assert!(!should_pre_trust("pi", true));
    }

    #[test]
    fn trust_keeps_mode_and_symlink() {
        use std::os::unix::fs::PermissionsExt;
        let (d, root, config) = setup(Some("{}"));
        std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = d.path().join("link.json");
        std::os::unix::fs::symlink(&config, &link).unwrap();
        assert_eq!(ensure_trusted(&link, &root).unwrap(), Outcome::Added);
        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        let mode = std::fs::metadata(&config).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(flag(&config, &root), Value::Bool(true));
    }

    #[test]
    fn trust_config_path_respects_claude_config_dir() {
        let env = |k: &str| match k {
            "CLAUDE_CONFIG_DIR" => Some("/cfg".to_string()),
            "HOME" => Some("/home/u".to_string()),
            _ => None,
        };
        assert_eq!(config_path(&env), Some(PathBuf::from("/cfg/.claude.json")));
        let env = |k: &str| (k == "HOME").then(|| "/home/u".to_string());
        assert_eq!(
            config_path(&env),
            Some(PathBuf::from("/home/u/.claude.json"))
        );
    }
}
