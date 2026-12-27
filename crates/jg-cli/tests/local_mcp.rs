//! `jonggrang machine mcp …` end to end, with a private HOME and
//! XDG_CONFIG_HOME, and `jonggrang __fake-mcp` as the MCP server.
use std::path::Path;
use std::process::{Command, Output, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

fn run(home: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(home)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_STATE_HOME", home.join(".state"))
        .env("NO_COLOR", "1")
        .env_remove("JG_ROOT")
        .env_remove("JG_AGENT")
        .stdin(Stdio::null())
        .output()
        .expect("spawn jonggrang")
}

fn ok(o: &Output) -> String {
    assert!(
        o.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn local_mcp_add_list_test_rm() {
    let d = tempfile::tempdir().unwrap();
    let home = d.path();
    ok(&run(
        home,
        &[
            "machine",
            "mcp",
            "add",
            "fake",
            "--env",
            "SECRET_TOKEN=hunter2",
            "--",
            BIN,
            "__fake-mcp",
            "--tools",
            "alpha,beta",
        ],
    ));
    let file = home.join(".config/jonggrang/local-mcp.toml");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(file.parent().unwrap()), 0o700);
    }

    let out = ok(&run(home, &["machine", "mcp", "list"]));
    assert!(out.contains("fake  enabled  stdio"), "{out}");
    assert!(out.contains("SECRET_TOKEN=***"), "{out}");
    assert!(!out.contains("hunter2"), "{out}");
    let out = ok(&run(home, &["--json", "machine", "mcp", "list"]));
    assert!(!out.contains("hunter2"), "{out}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v[0]["env_keys"], serde_json::json!(["SECRET_TOKEN"]));

    ok(&run(
        home,
        &["machine", "mcp", "tools", "fake", "--allow", "alpha"],
    ));
    let out = ok(&run(home, &["machine", "mcp", "test", "fake"]));
    assert!(out.contains("fake: 2 tool(s)"), "{out}");
    assert!(out.contains("  alpha\n"), "{out}");
    assert!(out.contains("  beta  (not allowed)"), "{out}");
    let out = ok(&run(home, &["machine", "mcp", "test", "fake", "--json"]));
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["tools"], serde_json::json!(["alpha", "beta"]));

    ok(&run(home, &["machine", "mcp", "rm", "fake"]));
    let out = ok(&run(home, &["machine", "mcp", "list"]));
    assert!(out.contains("no local MCP servers"), "{out}");
}

#[test]
fn local_mcp_import_from_claude_and_help() {
    let d = tempfile::tempdir().unwrap();
    let home = d.path();
    std::fs::write(
        home.join(".claude.json"),
        r#"{"mcpServers":{"Git_Hub":{"command":"npx","args":["gh"],"env":{"T":"v"}},
            "old":{"type":"sse","url":"https://x"}}}"#,
    )
    .unwrap();
    let out = ok(&run(home, &["machine", "mcp", "import"]));
    assert!(
        out.contains("+ git-hub  stdio  npx gh  (was Git_Hub)"),
        "{out}"
    );
    assert!(out.contains("- old  skipped: sse"), "{out}");
    assert!(out.contains("--yes"), "{out}");
    assert!(!home.join(".config/jonggrang/local-mcp.toml").exists());
    ok(&run(home, &["machine", "mcp", "import", "--yes"]));
    let out = ok(&run(home, &["machine", "mcp", "list"]));
    assert!(out.contains("git-hub  disabled  stdio"), "{out}");

    let out = ok(&run(home, &["machine", "mcp", "--help"]));
    assert!(out.contains("Usage: jonggrang machine mcp"), "{out}");
    for c in [
        "list", "add", "rm", "enable", "disable", "scope", "tools", "import", "test",
    ] {
        assert!(out.contains(&format!("  {c} ")), "{c}: {out}");
    }
    let o = run(home, &["machine", "mcp", "bogus"]);
    assert!(!o.status.success());
    let help = ok(&run(home, &["--help"]));
    assert!(!help.contains("__fake-mcp"), "hidden: {help}");
}
