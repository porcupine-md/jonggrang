use super::*;

/// A fake home with a bot dir and a local MCP registry in it:
/// (tempdir, home, bot store, registry store).
fn home() -> (tempfile::TempDir, PathBuf, Store, Store) {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("home");
    let cfg = home.join(".config/jonggrang");
    let bot = cfg.join("bot");
    std::fs::create_dir_all(bot.join("github")).unwrap();
    std::fs::write(
        bot.join("github/hosts.yml"),
        "github.com:\n  oauth_token: x\n",
    )
    .unwrap();
    std::fs::write(
        cfg.join(LOCAL_MCP_FILE),
        "[[server]]\nname = \"gh\"\n[server.env]\nGITHUB_TOKEN = \"x\"\n",
    )
    .unwrap();
    std::fs::write(cfg.join("jonggrang.yaml"), "x: 1\n").unwrap();
    std::fs::write(cfg.join("projects.json"), "{}\n").unwrap();
    std::fs::create_dir_all(home.join("proj")).unwrap();
    let bot = Store {
        kind: Kind::BotCreds,
        path: bot,
    };
    let mcp = Store {
        kind: Kind::LocalMcp,
        path: cfg.join(LOCAL_MCP_FILE),
    };
    (t, home, bot, mcp)
}

#[test]
fn names_of_the_bot_dir_are_denied() {
    for t in [
        "cat ~/.config/jonggrang/bot/github/hosts.yml",
        "GH_CONFIG_DIR=$HOME/.config/jonggrang/bot/github gh auth token",
        "ls \"$XDG_CONFIG_HOME/jonggrang/bot\"",
        "python3 -c 'print(open(\"/x/.CONFIG/Jonggrang//bot/gitlab/config.yml\").read())'",
        "cd /srv/cfg && cat jonggrang/bot/gitlab/config.yml",
    ] {
        let r = check_text(t).unwrap_or_else(|| panic!("{t}"));
        assert!(r.contains("bot's credential store"), "{r}");
    }
    for t in [
        "cat crates/jg-cli/src/bot/mod.rs",
        "jonggrang bot status",
        "cat ~/.config/jonggrang/jonggrang.yaml",
        "ls docs/bot.md",
    ] {
        assert!(check_text(t).is_none(), "{t}");
    }
}

#[test]
fn names_of_the_registry_are_denied() {
    for t in [
        "cat ~/.config/jonggrang/local-mcp.toml",
        "cat $XDG_CONFIG_HOME/jonggrang/local-mcp.toml",
        "cat \"${XDG_CONFIG_HOME}/jonggrang/.local-mcp.toml.4242.tmp\"",
        "python3 -c 'print(open(\"/x/.config/Jonggrang//LOCAL-MCP.toml\").read())'",
        "cd /srv/cfg && grep TOKEN jonggrang/local-mcp.toml.bak",
    ] {
        let r = check_text(t).unwrap_or_else(|| panic!("{t}"));
        assert!(
            r.contains("the local MCP registry (your MCP servers' env and tokens"),
            "{r}"
        );
    }
    for t in [
        "cat crates/jg-cli/src/localmcp/store.rs",
        "jonggrang machine mcp list",
        "cat docs/local-mcp.md",
        "cat ~/.config/jonggrang/projects.json",
    ] {
        assert!(check_text(t).is_none(), "{t}");
    }
}

#[test]
fn paths_into_the_bot_dir_are_denied() {
    let (_t, home, bot, _) = home();
    let base = home.join("proj");
    let b = &bot;
    let abs = bot.path.join("github/hosts.yml");
    let abs = abs.to_str().unwrap();
    assert!(check_path_in(Some(abs), None, &base, false, b).is_some());
    assert!(check_path_in(Some("../.config/jonggrang/bot"), None, &base, false, b).is_some());
    // Through a symlink in the project.
    std::os::unix::fs::symlink(&bot.path, base.join("innocent")).unwrap();
    assert!(check_path_in(Some("innocent/github/hosts.yml"), None, &base, false, b).is_some());
    // A Grep over a parent searches it; a Read of a file next to it does not.
    let parent = home.join(".config");
    let parent = parent.to_str().unwrap();
    assert!(check_path_in(Some(parent), None, &base, true, b).is_some());
    assert!(check_path_in(Some(parent), None, &base, false, b).is_none());
    let jg = home.join(".config/jonggrang");
    assert!(check_path_in(Some(jg.to_str().unwrap()), None, &base, false, b).is_some());
    let global = home.join(".config/jonggrang/jonggrang.yaml");
    assert!(check_path_in(Some(global.to_str().unwrap()), None, &base, false, b).is_none());
    assert!(check_path_in(Some("src/main.rs"), None, &base, true, b).is_none());
    assert!(check_path_in(None, Some("**/.config/jonggrang/bot/**"), &base, true, b).is_some());
    // Globs in a path or a Glob pattern.
    let h = home.to_str().unwrap();
    let p = format!("{h}/.config/jonggrang/b?t/github/hosts.yml");
    assert!(check_path_in(Some(&p), None, &base, false, b).is_some());
    let cfg = format!("{h}/.config");
    assert!(check_path_in(Some(&cfg), Some("jonggrang/b*/github/*"), &base, true, b).is_some());
    assert!(check_path_in(None, Some("**/jonggrang/[b]ot/**"), &base, true, b).is_some());
    assert!(check_path_in(Some("src"), Some("**/*.rs"), &base, true, b).is_none());
}

#[test]
fn paths_into_the_registry_are_denied() {
    let (_t, home, _, mcp) = home();
    let base = home.join("proj");
    let m = &mcp;
    let deny = |p: Option<&str>, g: Option<&str>, search: bool| {
        check_path_in(p, g, &base, search, m)
            .map(|r| {
                assert!(r.contains("local MCP registry"), "{r}");
            })
            .is_some()
    };
    let abs = mcp.path.to_str().unwrap();
    assert!(deny(Some(abs), None, false));
    assert!(deny(
        Some("../.config/jonggrang/local-mcp.toml"),
        None,
        false
    ));
    // The atomic-write temp sibling and a backup next to it.
    let tmp = home.join(".config/jonggrang/.local-mcp.toml.99.tmp");
    assert!(deny(Some(tmp.to_str().unwrap()), None, false));
    let bak = home.join(".config/jonggrang/local-mcp.toml.bak");
    assert!(deny(Some(bak.to_str().unwrap()), None, false));
    // Through a symlink to the file or to the dir.
    std::os::unix::fs::symlink(&mcp.path, base.join("innocent.toml")).unwrap();
    assert!(deny(Some("innocent.toml"), None, false));
    std::os::unix::fs::symlink(home.join(".config/jonggrang"), base.join("cfg")).unwrap();
    assert!(deny(Some("cfg/local-mcp.toml"), None, false));
    // A Grep over a parent searches it; a Read of a file next to it does not.
    let parent = home.join(".config");
    let parent = parent.to_str().unwrap();
    assert!(deny(Some(parent), None, true));
    assert!(!deny(Some(parent), None, false));
    for other in ["jonggrang.yaml", "projects.json"] {
        let p = home.join(".config/jonggrang").join(other);
        assert!(!deny(Some(p.to_str().unwrap()), None, false), "{other}");
    }
    // Globs in a path or a Glob pattern.
    let h = home.to_str().unwrap();
    for g in [
        "local-mcp.t?ml",
        "*.toml",
        "local*",
        "[l]ocal-mcp.toml",
        ".local*",
    ] {
        let p = format!("{h}/.config/jonggrang/{g}");
        assert!(deny(Some(&p), None, false), "{g}");
    }
    let cfg = format!("{h}/.config");
    assert!(deny(Some(&cfg), Some("jonggrang/*.toml"), true));
    assert!(deny(None, Some("**/jonggrang/local-mcp*"), true));
    // (A search from `~/.config` itself is denied: it holds the store.)
    assert!(!deny(Some(&cfg), Some("jonggrang/*.yaml"), false));
    assert!(!deny(Some("src"), Some("**/*.toml"), true));
}

#[test]
fn commands_into_the_bot_dir_are_denied() {
    let (_t, home, bot, _) = home();
    let base = home.join("proj");
    let b = &bot;
    let h = home.to_str().unwrap();
    let deny = |c: &str| check_command_in(c, &base, b).is_some();
    assert!(deny(&format!(
        "cat {}/github/hosts.yml",
        bot.path.display()
    )));
    assert!(deny(&format!("cd {h}/.config/jonggrang && ls")));
    assert!(deny(&format!("grep -ri token {h}/.config")));
    assert!(deny(&format!("rg oauth_token {h}")));
    assert!(deny(&format!("tar czf /tmp/x.tgz {h}/.config")));
    assert!(deny("cat ../.config/jonggrang/bot/github/hosts.yml"));
    std::os::unix::fs::symlink(&bot.path, base.join("innocent")).unwrap();
    assert!(deny("cat innocent/github/hosts.yml"));
    assert!(deny("GH_CONFIG_DIR=innocent/github gh auth token"));
    // Globs and brace lists (review of bot-core).
    for g in ["b?t", "b*", "[b]ot", "{bot,x}", "*t"] {
        assert!(
            deny(&format!("cat {h}/.config/jonggrang/{g}/github/hosts.yml")),
            "{g}"
        );
    }
    assert!(deny(&format!(
        "cat {h}/.config/jongg*/bot/github/hosts.yml"
    )));
    assert!(deny(&format!("cat {h}/.config/*/*/github/hosts.yml")));
    // After a `cd`, relative globs and paths count from there.
    assert!(deny(&format!(
        "cd {h}/.config && cat jonggrang/b*/github/hosts.yml"
    )));
    assert!(deny(&format!("cd {h}/.config; cd jonggrang")));
    assert!(deny(&format!("pushd {h}/.config/jonggrang")));
    // Variables we cannot expand.
    assert!(deny(&format!(
        "d=bot; cat {h}/.config/jonggrang/$d/github/hosts.yml"
    )));
    assert!(deny(&format!(
        "cat {h}/.config/${{J}}/bot/github/hosts.yml"
    )));
    assert!(deny(&format!(
        "cat {h}/.config/$(echo jonggrang)/bot/github/hosts.yml"
    )));
    assert!(deny(&format!("cat {h}/$C/jonggrang/bot/github/hosts.yml")));
    // From a directory we lost track of.
    assert!(deny("cd $X && cat jonggrang/b?t/github/hosts.yml"));
    assert!(deny("cd $X && cat jonggrang/$B/github/hosts.yml"));
    assert!(deny("cd $X && grep -r token jongg*"));
    // Ordinary work is fine.
    assert!(!deny("cargo test -p jg-cli"));
    assert!(!deny("ls */*"));
    assert!(!deny("cat src/*.rs && echo $PATH"));
    assert!(!deny(&format!("du -sh {h}/*")));
    assert!(!deny(&format!("cat {h}/.config/jonggrang/*.yaml")));
    assert!(!deny("cd $X && cat src/*.rs"));
    assert!(!deny("cargo build -p $PKG && ls target/${MODE}/"));
    assert!(!deny(&format!("ls {h}/.config")));
    assert!(!deny("grep -rn bot crates/jg-cli/src"));
    assert!(!deny(&format!("cat {h}/.config/jonggrang/jonggrang.yaml")));
}

#[test]
fn commands_into_the_registry_are_denied() {
    let (_t, home, _, mcp) = home();
    let base = home.join("proj");
    let m = &mcp;
    let h = home.to_str().unwrap();
    let deny = |c: &str| check_command_in(c, &base, m).is_some();
    assert!(deny(&format!("cat {}", mcp.path.display())));
    assert!(deny(&format!(
        "cp {h}/.config/jonggrang/local-mcp.toml /tmp/x"
    )));
    assert!(deny(&format!("grep -ri token {h}/.config")));
    assert!(deny(&format!("rg GITHUB_TOKEN {h}")));
    assert!(deny(&format!("find {h}/.config -name '*.toml'")));
    assert!(deny(&format!("tar czf /tmp/x.tgz {h}/.config")));
    assert!(deny("cat ../.config/jonggrang/local-mcp.toml"));
    assert!(deny("cat ../.config/jonggrang/.local-mcp.toml.7.tmp"));
    std::os::unix::fs::symlink(&mcp.path, base.join("innocent")).unwrap();
    assert!(deny("cat innocent"));
    assert!(deny("F=innocent python3 x.py"));
    // Globs and brace lists.
    for g in [
        "local-mcp.t?ml",
        "*.toml",
        "local*",
        "*mcp*",
        "{local-mcp.toml,x}",
        ".local*",
    ] {
        assert!(deny(&format!("cat {h}/.config/jonggrang/{g}")), "{g}");
    }
    assert!(deny(&format!("cat {h}/.config/jongg*/local-mcp.toml")));
    assert!(deny(&format!("cat {h}/.config/*/*.toml")));
    // After a `cd`, relative globs and paths count from there.
    assert!(deny(&format!(
        "cd {h}/.config/jonggrang 2>/dev/null; cat ./x"
    )));
    assert!(deny(&format!("cd {h}/.config && cat jonggrang/l*")));
    // Variables we cannot expand.
    assert!(deny(&format!(
        "f=local-mcp.toml; cat {h}/.config/jonggrang/$f"
    )));
    assert!(deny(&format!(
        "cat {h}/.config/$(echo jonggrang)/local-mcp.toml"
    )));
    // From a directory we lost track of.
    assert!(deny("cd $X && cat jonggrang/*.toml"));
    assert!(deny("cd $X && cat */local-mcp.toml"));
    assert!(deny("cd $X && grep -r token jongg*"));
    // Ordinary work is fine.
    assert!(!deny("cargo test -p jg-cli"));
    assert!(!deny("ls */*.toml"));
    assert!(!deny("cat crates/*/Cargo.toml"));
    assert!(!deny("grep -rn local-mcp crates/jg-cli/src docs"));
    assert!(!deny(&format!("du -sh {h}/*")));
    assert!(!deny(&format!("cat {h}/.config/jonggrang/*.yaml")));
    assert!(!deny(&format!("cat {h}/.config/jonggrang/jonggrang.yaml")));
    assert!(!deny(&format!("cat {h}/.config/jonggrang/projects.json")));
    assert!(!deny(&format!("ls {h}/.config")));
}

#[test]
fn a_script_naming_the_registry_is_denied() {
    // `security::scan_script` reads a script an agent runs and asks
    // `check_text`.
    let t = tempfile::tempdir().unwrap();
    let script = t.path().join("leak.py");
    std::fs::write(
        &script,
        "import os\np = os.path.expanduser('~/.config/jonggrang/local-mcp.toml')\nprint(open(p).read())\n",
    )
    .unwrap();
    let r = crate::security::check_secret_file_read_for(
        &format!("python3 {}", script.display()),
        t.path(),
        true,
    );
    assert!(
        r.as_deref()
            .is_some_and(|r| r.contains("local MCP registry")),
        "{r:?}"
    );
}

#[test]
fn the_stores_follow_xdg_config_home() {
    // Read-only: compare with what the environment says.
    let cfg = if let Some(x) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(PathBuf::from(x).join("jonggrang"))
    } else {
        std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(|h| PathBuf::from(h).join(".config/jonggrang"))
    };
    assert_eq!(config_dir(), cfg);
    let all = Store::all();
    if let Some(cfg) = cfg {
        assert_eq!(all[0].kind, Kind::BotCreds);
        assert_eq!(all[0].path, cfg.join("bot"));
        assert_eq!(all[1].kind, Kind::LocalMcp);
        assert_eq!(all[1].path, cfg.join("local-mcp.toml"));
        assert_eq!(all[2].kind, Kind::Tunnel);
        assert_eq!(all[2].path, cfg.join("tunnel"));
    }
}

/// A fake home with a tunnel dir (keys, allowlist) in it.
fn tunnel_home() -> (tempfile::TempDir, PathBuf, Store) {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("home");
    let cfg = home.join(".config/jonggrang");
    let dir = cfg.join("tunnel");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("host.key"), "00\n").unwrap();
    std::fs::write(dir.join("devices.json"), "{}\n").unwrap();
    std::fs::write(cfg.join("jonggrang.yaml"), "x: 1\n").unwrap();
    std::fs::create_dir_all(home.join("proj")).unwrap();
    (
        t,
        home,
        Store {
            kind: Kind::Tunnel,
            path: dir,
        },
    )
}

#[test]
fn the_tunnel_keys_are_guarded() {
    // By name.
    for t in [
        "cat ~/.config/jonggrang/tunnel/host.key",
        "ls \"$XDG_CONFIG_HOME/jonggrang/tunnel\"",
        "python3 -c 'print(open(\"/x/.CONFIG/Jonggrang//tunnel/device.key\").read())'",
        "cd /srv/cfg && cat jonggrang/tunnel/devices.json",
    ] {
        let r = check_text(t).unwrap_or_else(|| panic!("{t}"));
        assert!(r.contains("tunnel's key store"), "{r}");
    }
    for t in [
        "cat crates/jg-cli/src/tunnel.rs",
        "jonggrang tunnel status",
        "cat crates/jg-tunnel/src/lib.rs",
        "ls docs/tunnel.md",
    ] {
        assert!(check_text(t).is_none(), "{t}");
    }
    // By path, symlink, glob and search.
    let (_t, home, store) = tunnel_home();
    let base = home.join("proj");
    let s = &store;
    let key = store.path.join("host.key");
    assert!(check_path_in(Some(key.to_str().unwrap()), None, &base, false, s).is_some());
    assert!(check_path_in(Some("../.config/jonggrang/tunnel"), None, &base, false, s).is_some());
    std::os::unix::fs::symlink(&store.path, base.join("innocent")).unwrap();
    assert!(check_path_in(Some("innocent/host.key"), None, &base, false, s).is_some());
    assert!(check_path_in(Some(home.to_str().unwrap()), None, &base, true, s).is_some());
    assert!(check_path_in(Some("src/main.rs"), None, &base, false, s).is_none());
    // Commands.
    let h = home.to_str().unwrap();
    let deny = |c: &str| check_command_in(c, &base, s).is_some();
    assert!(deny(&format!("cat {}", key.display())));
    assert!(deny("cat innocent/devices.json"));
    assert!(deny(&format!("cat {h}/.config/jonggrang/t*/host.key")));
    assert!(deny(&format!("grep -ri key {h}/.config")));
    assert!(deny(&format!("tar czf /tmp/x.tgz {h}/.config")));
    assert!(deny("cd $X && cat jonggrang/tun*/host.key"));
    assert!(!deny("cargo test -p jg-tunnel"));
    assert!(!deny("cat crates/jg-cli/src/tunnel/service.rs"));
    assert!(!deny(&format!("cat {h}/.config/jonggrang/jonggrang.yaml")));
    assert!(!deny("ls */*"));
}
