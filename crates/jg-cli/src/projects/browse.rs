//! `jonggrang projects ls|new|dir`: candi's "Open project" picker browses and
//! creates folders on the server through these (run with `jonggrang.exec`),
//! so a client of `jonggrang attach --remote` sees the server's filesystem,
//! where the team runs. The JSON shapes are a contract with
//! candi/src/client/shell/project_picker.rs and docs/sessions.md.
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Most folders one `ls` returns (sorted by name; `truncated` says more exist).
pub const LS_CAP: usize = 200;

/// `~` and `~/…` written out with `home`; anything else as typed.
pub fn expand(typed: &str, home: &Path) -> PathBuf {
    if typed == "~" {
        return home.to_path_buf();
    }
    match typed.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(typed),
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// An absolute, existing directory from a typed path (`~` expanded).
fn folder(typed: &str, home: &Path) -> anyhow::Result<PathBuf> {
    let path = expand(typed.trim(), home);
    if !path.is_absolute() {
        anyhow::bail!("{} is not an absolute path", path.display());
    }
    if !path.is_dir() {
        anyhow::bail!("{} is not a folder", path.display());
    }
    Ok(std::fs::canonicalize(&path).unwrap_or(path))
}

/// `ls`: the sub-folders of `dir` whose names start with `prefix` (hidden
/// ones only when `prefix` starts with `.`), sorted, at most [`LS_CAP`].
pub fn ls(dir: &str, prefix: &str, home: &Path) -> anyhow::Result<Value> {
    let path = folder(dir, home)?;
    let entries = std::fs::read_dir(&path)
        .map_err(|e| anyhow::anyhow!("cannot read {}: {e}", path.display()))?;
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with(prefix))
        .filter(|n| prefix.starts_with('.') || !n.starts_with('.'))
        .collect();
    names.sort();
    let truncated = names.len() > LS_CAP;
    names.truncate(LS_CAP);
    let rows: Vec<Value> = names
        .iter()
        .map(|n| {
            let p = path.join(n);
            json!({
                "name": n,
                "project": p.join(".jonggrang").is_dir(),
                "git": p.join(".git").exists(),
            })
        })
        .collect();
    Ok(json!({
        "home": home,
        "dir": path,
        "entries": rows,
        "truncated": truncated,
    }))
}

/// A new project's folder name: one path component, not a flag.
pub fn check_name(name: &str) -> anyhow::Result<()> {
    if name.is_empty() {
        anyhow::bail!("type a project name");
    }
    if name == "." || name == ".." || name.contains('/') || name.contains('\\') {
        anyhow::bail!("a project name is one folder name (no `/`)");
    }
    if name.starts_with('-') {
        anyhow::bail!("a project name cannot start with `-`");
    }
    if name.chars().any(char::is_control) {
        anyhow::bail!("a project name cannot hold control characters");
    }
    if name.len() > 200 {
        anyhow::bail!("a project name is at most 200 bytes");
    }
    Ok(())
}

/// `new`: create `<parent>/<name>` (an existing empty folder is reused, a
/// non-empty one refused) and run `git init` in it. `projects_dir` (the
/// projects folder, see [`dir`]) is created when it is the parent and
/// missing; `parent: None` means it.
pub fn new(
    parent: Option<&str>,
    name: &str,
    home: &Path,
    projects_dir: &Path,
) -> anyhow::Result<Value> {
    let name = name.trim();
    check_name(name)?;
    let wanted = match parent {
        Some(typed) => expand(typed.trim(), home),
        None => projects_dir.to_path_buf(),
    };
    if wanted == projects_dir {
        super::clone::ensure_dir(projects_dir)?;
    }
    let parent = folder(&wanted.to_string_lossy(), home)?;
    let path = parent.join(name);
    if path.exists() {
        let empty = path.is_dir()
            && std::fs::read_dir(&path).is_ok_and(|mut entries| entries.next().is_none());
        if !empty {
            anyhow::bail!("{} already exists", path.display());
        }
    } else {
        std::fs::create_dir(&path)
            .map_err(|e| anyhow::anyhow!("cannot create {}: {e}", path.display()))?;
    }
    let git = path.join(".git").exists()
        || std::process::Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
    Ok(json!({ "path": path, "git": git }))
}

/// `jonggrang projects ls <dir> [--prefix P]`.
pub fn run_ls(dir: &str, prefix: Option<&str>, json: bool) -> anyhow::Result<i32> {
    let doc = ls(dir, prefix.unwrap_or(""), &home())?;
    if json {
        crate::task::print_json(&doc);
    } else {
        for row in doc["entries"].as_array().into_iter().flatten() {
            println!("{}/", row["name"].as_str().unwrap_or(""));
        }
    }
    Ok(0)
}

/// `dir`: the projects folder (`{dir, home, host, exists}`).
pub fn dir(projects_dir: &Path, home: &Path, host: &str) -> Value {
    json!({
        "dir": projects_dir,
        "home": home,
        "host": host,
        "exists": projects_dir.is_dir(),
    })
}

/// `jonggrang projects dir`.
pub fn run_dir(json: bool) -> anyhow::Result<i32> {
    let home = home();
    let projects_dir = super::clone::projects_dir(&home)?;
    if json {
        crate::task::print_json(&dir(&projects_dir, &home, &super::clone::host_name()));
    } else {
        println!("{}", projects_dir.display());
    }
    Ok(0)
}

/// `jonggrang projects new [<parent>] <name>`.
pub fn run_new(parent: Option<&str>, name: &str, json: bool) -> anyhow::Result<i32> {
    let home = home();
    let projects_dir = super::clone::projects_dir(&home)?;
    let doc = new(parent, name, &home, &projects_dir)?;
    if json {
        crate::task::print_json(&doc);
    } else {
        println!("{}", doc["path"].as_str().unwrap_or(""));
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn ls_lists_folders_with_markers_and_hides_dot_folders() {
        let t = tmp();
        let base = t.path();
        for d in ["alpha", "alpine", "beta", ".hidden"] {
            std::fs::create_dir(base.join(d)).unwrap();
        }
        std::fs::create_dir(base.join("alpha/.jonggrang")).unwrap();
        std::fs::create_dir(base.join("beta/.git")).unwrap();
        std::fs::write(base.join("alpaca.txt"), "x").unwrap();
        let dir = base.display().to_string();
        let doc = ls(&dir, "", base).unwrap();
        let names: Vec<&str> = doc["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["alpha", "alpine", "beta"]);
        assert_eq!(doc["entries"][0]["project"], true);
        assert_eq!(doc["entries"][2]["git"], true);
        assert_eq!(doc["truncated"], false);
        assert_eq!(
            ls(&dir, "al", base).unwrap()["entries"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            ls(&dir, ".", base).unwrap()["entries"][0]["name"],
            ".hidden"
        );
        // `~` is the server's home.
        let home = ls("~", "b", base).unwrap();
        assert_eq!(home["entries"][0]["name"], "beta");
        assert_eq!(home["home"], base.display().to_string());
        assert!(ls("relative", "", base).is_err());
        assert!(ls(&format!("{dir}/alpaca.txt"), "", base).is_err());
    }

    #[test]
    fn ls_caps_the_count() {
        let t = tmp();
        for i in 0..LS_CAP + 3 {
            std::fs::create_dir(t.path().join(format!("d{i:04}"))).unwrap();
        }
        let doc = ls(&t.path().display().to_string(), "", t.path()).unwrap();
        assert_eq!(doc["entries"].as_array().unwrap().len(), LS_CAP);
        assert_eq!(doc["truncated"], true);
    }

    #[test]
    fn new_creates_inits_and_refuses_a_full_folder() {
        let t = tmp();
        let base = t.path();
        let pd = base.join("workspaces");
        let new = |parent: &str, name: &str, home: &Path| new(Some(parent), name, home, &pd);
        let doc = new("~", "shop", base).unwrap();
        let path = PathBuf::from(doc["path"].as_str().unwrap());
        assert!(path.is_dir());
        assert_eq!(path.file_name().unwrap(), "shop");
        if doc["git"] == true {
            assert!(path.join(".git").exists());
        }
        // Now it holds .git (or git is missing: put a file there).
        std::fs::write(path.join("x"), "x").unwrap();
        assert!(new("~", "shop", base).is_err(), "non-empty is refused");
        std::fs::create_dir(base.join("empty")).unwrap();
        assert!(new("~", "empty", base).is_ok(), "an empty folder is reused");
        for bad in ["", ".", "..", "a/b", "-x", "a\nb"] {
            assert!(new("~", bad, base).is_err(), "{bad:?}");
        }
        assert!(new("relative", "p", base).is_err());
        assert!(new("/nonexistent-parent-dir-x", "p", base).is_err());
        assert!(!pd.exists(), "only the projects folder is created");
    }

    #[test]
    fn new_without_a_parent_creates_in_the_projects_folder() {
        let t = tmp();
        // new() canonicalizes: on macOS the temp dir under /var is really
        // /private/var.
        let base = &std::fs::canonicalize(t.path()).unwrap();
        let pd = base.join("ws/deeper");
        let doc = new(None, "app", base, &pd).unwrap();
        assert_eq!(doc["path"], pd.join("app").display().to_string());
        assert!(pd.join("app").is_dir());
        // The projects folder typed out is created as well.
        let other = base.join("w2");
        let typed = other.display().to_string();
        assert!(new(Some(&typed), "b", base, &other).is_ok());
        let doc = dir(&pd, base, "box");
        assert_eq!(doc["dir"], pd.display().to_string());
        assert_eq!(doc["host"], "box");
        assert_eq!(doc["exists"], true);
        assert_eq!(dir(&base.join("nope"), base, "")["exists"], false);
    }
}
