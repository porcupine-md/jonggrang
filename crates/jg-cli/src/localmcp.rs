//! Local MCP servers for remote teams: `jonggrang machine mcp …`
//! (docs/local-mcp.md).
//!
//! The registry lives only on the user's own machine ([`store`]). A later
//! attach forwards the enabled, in-scope entries to the remote team over a
//! reverse SSH socket; the server only learns names and allowed tool names.
pub mod bridge;
pub mod confirm;
pub mod fake;
pub mod forward;
pub mod import;
pub mod probe;
pub mod proxy;
pub mod store;
pub mod wire;

use anyhow::{bail, Context};
use clap::{Parser, Subcommand};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use store::{Entry, Registry, Scope, Transport};

/// `jonggrang machine mcp`: MCP servers registered on this machine, for
/// your remote teams.
#[derive(Parser, Debug)]
#[command(
    name = "jonggrang machine mcp",
    disable_version_flag = true,
    about = "MCP servers kept on this machine and loaded into your remote team's agents \
             while you are attached (docs/local-mcp.md). Stored only here, in \
             ~/.config/jonggrang/local-mcp.toml (0600); commands, env values, headers \
             and tokens never leave this machine."
)]
pub struct McpCli {
    /// Machine-readable JSON output.
    #[arg(long, global = true)]
    pub json: bool,
    #[command(subcommand)]
    pub cmd: McpCmd,
}

#[derive(Subcommand, Debug)]
pub enum McpCmd {
    /// The registered servers. Env and header values are never shown,
    /// only their keys.
    List,
    /// Register a server: `add <name> [--env K=V] [--cwd DIR] -- <command>
    /// [args…]` (stdio), or `add <name> --url <url> [--header K=V]` (http).
    /// New servers are enabled, for every machine and session.
    ///
    /// Examples:
    ///   jonggrang machine mcp add github --env GITHUB_TOKEN=ghp_… -- npx -y @modelcontextprotocol/server-github
    ///   jonggrang machine mcp add docs --url https://example.com/mcp --header "Authorization=Bearer …"
    #[command(verbatim_doc_comment)]
    Add {
        /// a-z, 0-9 and '-': agents see the tools as mcp__local-<name>__*.
        name: String,
        /// An http (streamable HTTP) MCP endpoint instead of a command.
        #[arg(long, conflicts_with_all = ["env", "cwd"])]
        url: Option<String>,
        /// An http header for --url, K=V (repeatable).
        #[arg(long = "header", value_name = "K=V", requires = "url")]
        headers: Vec<String>,
        /// An environment variable for the command, K=V (repeatable).
        #[arg(long = "env", value_name = "K=V")]
        env: Vec<String>,
        /// The command's working directory.
        #[arg(long, value_name = "DIR")]
        cwd: Option<String>,
        /// Register it disabled.
        #[arg(long)]
        disabled: bool,
        /// Replace a server of the same name.
        #[arg(long)]
        force: bool,
        /// The stdio command and its arguments, after `--`.
        #[arg(last = true, value_name = "COMMAND")]
        command: Vec<String>,
    },
    /// Remove a server.
    Rm { name: String },
    /// Forward a server to your remote teams (when in scope).
    Enable { name: String },
    /// Stop forwarding a server; it stays registered.
    Disable { name: String },
    /// Where a server is forwarded: --all, or only the given machine labels
    /// (`jonggrang machine list`) and remote session names. No flag: show it.
    Scope {
        name: String,
        /// Every machine and session.
        #[arg(long, conflicts_with_all = ["machines", "sessions"])]
        all: bool,
        /// A saved machine's label (repeatable).
        #[arg(long = "machine", value_name = "LABEL")]
        machines: Vec<String>,
        /// A remote session name (repeatable).
        #[arg(long = "session", value_name = "NAME")]
        sessions: Vec<String>,
    },
    /// Which of a server's tools agents may call: --allow t1,t2, or --all.
    /// No flag: show it.
    Tools {
        name: String,
        /// Only these tools (comma-separated).
        #[arg(
            long,
            value_delimiter = ',',
            value_name = "TOOLS",
            conflicts_with = "all"
        )]
        allow: Vec<String>,
        /// Every tool.
        #[arg(long)]
        all: bool,
    },
    /// Whether agents' calls of a server's tools wait for your approval
    /// (a prompt in your candi while you are attached; no answer in 60s
    /// denies): `on` or `off`. No value: show it.
    Confirm {
        name: String,
        #[arg(value_parser = ["on", "off"])]
        state: Option<String>,
    },
    /// Copy your Claude Code MCP servers (user scope: ~/.claude.json and
    /// ~/.claude/settings.json) into the registry, disabled. Shows what it
    /// would import; imports after a y on a terminal, or with --yes.
    Import {
        /// Where to import from.
        #[arg(long, default_value = "claude", value_parser = ["claude"])]
        from: String,
        /// Import without asking.
        #[arg(long, short = 'y')]
        yes: bool,
    },
    /// Start a stdio server here, run initialize and tools/list, print its
    /// tool names, stop it.
    Test {
        name: String,
        /// Give up after this many seconds.
        #[arg(long, default_value_t = 30, value_name = "SECS")]
        timeout: u64,
    },
}

/// `jonggrang machine mcp <args…>` (`args` after `mcp`).
pub fn run_args(args: &[String], json: bool) -> anyhow::Result<i32> {
    let argv = std::iter::once("jonggrang machine mcp".to_string()).chain(args.iter().cloned());
    let cli = match McpCli::try_parse_from(argv) {
        Ok(c) => c,
        Err(e) => {
            let _ = e.print();
            return Ok(e.exit_code());
        }
    };
    let path = store::default_path()
        .context("neither $XDG_CONFIG_HOME nor $HOME is set: nowhere to keep local MCP servers")?;
    run(cli.cmd, &path, json || cli.json)
}

/// `K=V` pairs.
fn pairs(items: &[String], what: &str) -> anyhow::Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for item in items {
        let Some((k, v)) = item.split_once('=').filter(|(k, _)| !k.trim().is_empty()) else {
            bail!("bad {what} {item:?}: give KEY=VALUE");
        };
        out.insert(k.trim().to_string(), v.to_string());
    }
    Ok(out)
}

/// An entry as `list` shows it: keys of env and headers, never values.
pub fn view(e: &Entry) -> Value {
    let mut v = json!({
        "name": e.name,
        "enabled": e.enabled,
        "transport": e.transport.kind(),
        "scope": e.scope,
        "tools": e.tools,
        "confirm": e.confirm,
    });
    match &e.transport {
        Transport::Stdio {
            command, args, cwd, ..
        } => {
            v["command"] = json!(command);
            v["args"] = json!(args);
            v["cwd"] = json!(cwd);
            v["env_keys"] = json!(e.transport.secret_keys());
        }
        Transport::Http { url, .. } => {
            v["url"] = json!(url);
            v["header_keys"] = json!(e.transport.secret_keys());
        }
    }
    v
}

fn masked(keys: &[String]) -> String {
    keys.iter()
        .map(|k| format!("{k}=***"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The `list` table.
pub fn render_list(reg: &Registry) -> String {
    if reg.servers.is_empty() {
        return "no local MCP servers (add one: jonggrang machine mcp add <name> -- <command>, \
                or import yours: jonggrang machine mcp import)\n"
            .into();
    }
    let mut out = String::new();
    for e in &reg.servers {
        let state = if e.enabled { "enabled" } else { "disabled" };
        out.push_str(&format!(
            "{}  {state}  {}  {}\n",
            e.name,
            e.transport.kind(),
            e.transport.target()
        ));
        let keys = e.transport.secret_keys();
        if !keys.is_empty() {
            let what = match e.transport {
                Transport::Stdio { .. } => "env",
                Transport::Http { .. } => "headers",
            };
            out.push_str(&format!("    {what}: {}\n", masked(&keys)));
        }
        if let Transport::Stdio { cwd: Some(c), .. } = &e.transport {
            out.push_str(&format!("    cwd: {c}\n"));
        }
        let tools = if e.tools.is_empty() {
            "all".to_string()
        } else {
            e.tools.join(",")
        };
        out.push_str(&format!(
            "    scope: {}  tools: {tools}{}\n",
            e.scope.describe(),
            if e.confirm { "  confirm: on" } else { "" }
        ));
    }
    out
}

fn done(json: bool, e: &Entry, line: String) -> anyhow::Result<i32> {
    if json {
        println!("{}", json!({"ok": true, "server": view(e)}));
    } else {
        println!("{line}");
    }
    Ok(0)
}

fn confirm(question: &str) -> bool {
    use std::io::{IsTerminal, Write};
    if !(std::io::stdin().is_terminal() && std::io::stderr().is_terminal()) {
        return false;
    }
    eprint!("{question} [y/N] ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).is_ok()
        && matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// Run one command against the registry at `path`.
pub fn run(cmd: McpCmd, path: &std::path::Path, json: bool) -> anyhow::Result<i32> {
    let mut reg = Registry::load(path)?;
    match cmd {
        McpCmd::List => {
            if json {
                let v: Vec<Value> = reg.servers.iter().map(view).collect();
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else {
                print!("{}", render_list(&reg));
            }
            Ok(0)
        }
        McpCmd::Add {
            name,
            url,
            headers,
            env,
            cwd,
            disabled,
            force,
            command,
        } => {
            let transport = match (url, command.split_first()) {
                (Some(_), Some(_)) => bail!("give either --url or a command after --, not both"),
                (None, None) => bail!(
                    "give a command after -- (jonggrang machine mcp add {name} -- <command> [args…]) \
                     or --url <url>"
                ),
                (Some(url), None) => {
                    if !(url.starts_with("http://") || url.starts_with("https://")) {
                        bail!("bad --url {url:?}: give an http:// or https:// URL");
                    }
                    Transport::Http {
                        url,
                        headers: pairs(&headers, "--header")?,
                    }
                }
                (None, Some((cmd, args))) => Transport::Stdio {
                    command: cmd.clone(),
                    args: args.to_vec(),
                    cwd,
                    env: pairs(&env, "--env")?,
                },
            };
            let entry = Entry {
                name: name.clone(),
                enabled: !disabled,
                confirm: false,
                tools: vec![],
                scope: Scope::everywhere(),
                transport,
            };
            reg.add(entry.clone(), force)?;
            reg.save(path)?;
            done(
                json,
                &entry,
                format!(
                    "added local MCP server {name} ({}, {}); agents see it as local-{name} \
                     while you are attached",
                    entry.transport.kind(),
                    if entry.enabled { "enabled" } else { "disabled" }
                ),
            )
        }
        McpCmd::Rm { name } => {
            let e = reg.remove(&name)?;
            reg.save(path)?;
            done(json, &e, format!("removed local MCP server {name}"))
        }
        McpCmd::Enable { name } => set_enabled(&mut reg, path, &name, true, json),
        McpCmd::Disable { name } => set_enabled(&mut reg, path, &name, false, json),
        McpCmd::Scope {
            name,
            all,
            machines,
            sessions,
        } => {
            let e = reg.get_mut(&name)?;
            if all || !machines.is_empty() || !sessions.is_empty() {
                e.scope = Scope {
                    all,
                    machines,
                    sessions,
                };
                let e = e.clone();
                reg.save(path)?;
                return done(json, &e, format!("{name} scope: {}", e.scope.describe()));
            }
            let e = e.clone();
            done(json, &e, format!("{name} scope: {}", e.scope.describe()))
        }
        McpCmd::Tools { name, allow, all } => {
            let e = reg.get_mut(&name)?;
            let allow: Vec<String> = allow
                .into_iter()
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect();
            let changed = all || !allow.is_empty();
            if changed {
                e.tools = if all { vec![] } else { allow };
            }
            let e = e.clone();
            if changed {
                reg.save(path)?;
            }
            let tools = if e.tools.is_empty() {
                "all".to_string()
            } else {
                e.tools.join(",")
            };
            done(json, &e, format!("{name} tools: {tools}"))
        }
        McpCmd::Confirm { name, state } => {
            let e = reg.get_mut(&name)?;
            if let Some(st) = &state {
                e.confirm = st == "on";
            }
            let e = e.clone();
            if state.is_some() {
                reg.save(path)?;
            }
            let on = if e.confirm { "on" } else { "off" };
            done(json, &e, format!("{name} confirm: {on}"))
        }
        McpCmd::Import { from: _, yes } => {
            let home = std::env::var_os("HOME")
                .filter(|h| !h.is_empty())
                .map(PathBuf::from)
                .context("$HOME is not set: cannot find the Claude Code config")?;
            let found = import::scan(&import::claude_files(&home), &reg)?;
            import_found(&mut reg, path, found, yes, json)
        }
        McpCmd::Test { name, timeout } => {
            let e = reg
                .get(&name)
                .with_context(|| format!("no local MCP server named {name:?}"))?;
            if let Transport::Http { .. } = e.transport {
                bail!(
                    "`test` runs stdio servers only for now; {name} is http ({})",
                    e.transport.target()
                );
            }
            let p = probe::probe(
                probe::command(&e.transport)?,
                std::time::Duration::from_secs(timeout.max(1)),
            )
            .with_context(|| format!("testing local MCP server {name}"))?;
            if json {
                println!(
                    "{}",
                    json!({"ok": true, "name": name, "server": p.server, "tools": p.tools})
                );
            } else {
                println!(
                    "{name}: {} tool(s){}",
                    p.tools.len(),
                    p.server.map(|s| format!(" from {s}")).unwrap_or_default()
                );
                for t in &p.tools {
                    let mark = if e.allows_tool(t) {
                        ""
                    } else {
                        "  (not allowed)"
                    };
                    println!("  {t}{mark}");
                }
            }
            Ok(0)
        }
    }
}

fn set_enabled(
    reg: &mut Registry,
    path: &std::path::Path,
    name: &str,
    on: bool,
    json: bool,
) -> anyhow::Result<i32> {
    let e = reg.get_mut(name)?;
    e.enabled = on;
    let e = e.clone();
    reg.save(path)?;
    let state = if on { "enabled" } else { "disabled" };
    done(json, &e, format!("{name} {state}"))
}

fn import_found(
    reg: &mut Registry,
    path: &std::path::Path,
    found: Vec<import::Found>,
    yes: bool,
    json: bool,
) -> anyhow::Result<i32> {
    let new: Vec<Entry> = found.iter().filter_map(|f| f.entry.clone().ok()).collect();
    if !json {
        if found.is_empty() {
            println!("no Claude Code MCP servers found (user scope: ~/.claude.json, ~/.claude/settings.json)");
            return Ok(0);
        }
        for f in &found {
            match &f.entry {
                Ok(e) => println!(
                    "  + {}  {}  {}{}",
                    e.name,
                    e.transport.kind(),
                    e.transport.target(),
                    if e.name == f.original {
                        String::new()
                    } else {
                        format!("  (was {})", f.original)
                    }
                ),
                Err(why) => println!("  - {}  skipped: {why}", f.original),
            }
        }
    }
    let go = !new.is_empty()
        && (yes || (!json && confirm(&format!("import {} server(s), disabled?", new.len()))));
    if go {
        for e in &new {
            reg.add(e.clone(), false)?;
        }
        reg.save(path)?;
    }
    if json {
        let v: Vec<Value> = found
            .iter()
            .map(|f| match &f.entry {
                Ok(e) => json!({"original": f.original, "source": f.source, "server": view(e)}),
                Err(why) => json!({"original": f.original, "source": f.source, "skipped": why}),
            })
            .collect();
        println!("{}", json!({"imported": go, "found": v}));
    } else if go {
        println!(
            "imported {} server(s), disabled: enable each with `jonggrang machine mcp enable <name>`",
            new.len()
        );
    } else if !new.is_empty() {
        println!("nothing imported: run again with --yes to import them");
    } else {
        println!("nothing new to import");
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cli(args: &[&str]) -> McpCmd {
        McpCli::try_parse_from(std::iter::once("x").chain(args.iter().copied()))
            .unwrap()
            .cmd
    }

    fn reg_at(d: &tempfile::TempDir) -> PathBuf {
        d.path().join("jonggrang").join(store::FILE)
    }

    #[test]
    fn add_stdio_and_http_then_list_masks_values() {
        let d = tempfile::tempdir().unwrap();
        let p = reg_at(&d);
        run(
            cli(&[
                "add",
                "gh",
                "--env",
                "TOKEN=s3cret",
                "--cwd",
                "/tmp",
                "--",
                "npx",
                "-y",
                "srv",
            ]),
            &p,
            false,
        )
        .unwrap();
        run(
            cli(&[
                "add",
                "web",
                "--url",
                "https://x/mcp",
                "--header",
                "Authorization=Bearer t0k",
            ]),
            &p,
            false,
        )
        .unwrap();
        let reg = Registry::load(&p).unwrap();
        assert_eq!(reg.servers.len(), 2);
        assert!(reg.servers.iter().all(|e| e.enabled && e.scope.all));
        let text = render_list(&reg);
        assert!(
            text.contains("TOKEN=***") && text.contains("Authorization=***"),
            "{text}"
        );
        assert!(!text.contains("s3cret") && !text.contains("t0k"), "{text}");
        let j = serde_json::to_string(&reg.servers.iter().map(view).collect::<Vec<_>>()).unwrap();
        assert!(!j.contains("s3cret") && !j.contains("t0k"), "{j}");
        assert!(j.contains("\"env_keys\":[\"TOKEN\"]"), "{j}");
    }

    #[test]
    fn add_refuses_bad_input() {
        let d = tempfile::tempdir().unwrap();
        let p = reg_at(&d);
        assert!(run(cli(&["add", "x"]), &p, false).is_err());
        assert!(run(cli(&["add", "x", "--url", "ftp://u"]), &p, false).is_err());
        assert!(run(cli(&["add", "Bad", "--", "c"]), &p, false).is_err());
        assert!(run(cli(&["add", "x", "--env", "NOEQ", "--", "c"]), &p, false).is_err());
        assert!(McpCli::try_parse_from(["x", "add", "x", "--url", "u", "--env", "A=b"]).is_err());
        assert!(McpCli::try_parse_from(["x", "add", "x", "--header", "A=b", "--", "c"]).is_err());
        run(cli(&["add", "x", "--", "c"]), &p, false).unwrap();
        assert!(run(cli(&["add", "x", "--", "d"]), &p, false).is_err());
        run(
            cli(&["add", "x", "--force", "--disabled", "--", "d"]),
            &p,
            false,
        )
        .unwrap();
        let reg = Registry::load(&p).unwrap();
        assert!(!reg.servers[0].enabled);
        assert_eq!(reg.servers[0].transport.target(), "d");
    }

    #[test]
    fn enable_disable_scope_tools_rm() {
        let d = tempfile::tempdir().unwrap();
        let p = reg_at(&d);
        run(cli(&["add", "x", "--", "c"]), &p, false).unwrap();
        run(cli(&["disable", "x"]), &p, false).unwrap();
        assert!(!Registry::load(&p).unwrap().servers[0].enabled);
        run(cli(&["enable", "x"]), &p, false).unwrap();
        run(
            cli(&[
                "scope",
                "x",
                "--machine",
                "box",
                "--session",
                "proj",
                "--session",
                "p2",
            ]),
            &p,
            false,
        )
        .unwrap();
        let e = Registry::load(&p).unwrap().servers[0].clone();
        assert!(e.enabled && !e.scope.all);
        assert_eq!(e.scope.machines, ["box"]);
        assert_eq!(e.scope.sessions, ["proj", "p2"]);
        assert!(McpCli::try_parse_from(["x", "scope", "x", "--all", "--machine", "b"]).is_err());
        run(cli(&["scope", "x"]), &p, false).unwrap(); // shows, keeps
        assert!(!Registry::load(&p).unwrap().servers[0].scope.all);
        run(cli(&["scope", "x", "--all"]), &p, false).unwrap();
        run(cli(&["tools", "x", "--allow", "a, b"]), &p, false).unwrap();
        assert_eq!(Registry::load(&p).unwrap().servers[0].tools, ["a", "b"]);
        run(cli(&["tools", "x", "--all"]), &p, false).unwrap();
        run(cli(&["confirm", "x", "on"]), &p, false).unwrap();
        assert!(Registry::load(&p).unwrap().servers[0].confirm);
        assert!(render_list(&Registry::load(&p).unwrap()).contains("confirm: on"));
        run(cli(&["confirm", "x"]), &p, false).unwrap(); // shows, keeps
        assert!(Registry::load(&p).unwrap().servers[0].confirm);
        assert!(McpCli::try_parse_from(["x", "confirm", "x", "maybe"]).is_err());
        run(cli(&["confirm", "x", "off"]), &p, false).unwrap();
        assert!(!Registry::load(&p).unwrap().servers[0].confirm);
        let e = Registry::load(&p).unwrap().servers[0].clone();
        assert!(e.scope.all && e.tools.is_empty());
        assert!(run(cli(&["enable", "nope"]), &p, false).is_err());
        run(cli(&["rm", "x"]), &p, false).unwrap();
        assert!(Registry::load(&p).unwrap().servers.is_empty());
        assert!(run(cli(&["rm", "x"]), &p, false).is_err());
    }

    #[test]
    fn import_needs_yes_off_a_terminal() {
        let d = tempfile::tempdir().unwrap();
        let p = reg_at(&d);
        std::fs::write(
            d.path().join(".claude.json"),
            r#"{"mcpServers":{"a":{"command":"x"}}}"#,
        )
        .unwrap();
        let mut reg = Registry::default();
        let found = import::scan(&import::claude_files(d.path()), &reg).unwrap();
        import_found(&mut reg, &p, found.clone(), false, true).unwrap();
        assert!(
            Registry::load(&p).unwrap().servers.is_empty(),
            "no --yes: nothing written"
        );
        import_found(&mut reg, &p, found, true, true).unwrap();
        let saved = Registry::load(&p).unwrap();
        assert_eq!(saved.servers.len(), 1);
        assert!(!saved.servers[0].enabled, "imported disabled");
    }
}
