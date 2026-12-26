//! `memory *`: the project memory graph for humans (and Pi's `jg_mem_*`
//! tools, through `--json`). See docs/architecture.md "Project memory".
use crate::project::{agent_opt, Project};
use crate::style::*;
use crate::task::print_json;
use anyhow::{bail, Context};
use clap::Subcommand;
use jg_core::memory::{self, Graph};
use jg_proto::*;
use serde_json::json;
use std::collections::HashMap;

#[derive(Subcommand)]
pub enum MemoryCmd {
    /// Current nodes (not superseded), newest first.
    List {
        /// Also superseded and retracted nodes.
        #[arg(long)]
        all: bool,
        /// Only nodes about this path or glob.
        #[arg(long)]
        path: Option<String>,
    },
    /// One node with its links and older versions.
    Show { id: String },
    /// Search by text and/or path (plus nodes linked to the matches).
    Search {
        query: Vec<String>,
        /// Only nodes about this path or glob.
        #[arg(long)]
        path: Option<String>,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    /// Check the node files: parse errors, forks, dangling links, git-ignored.
    /// Also lists pending memory: uncommitted nodes of cancelled tasks.
    Doctor {
        /// First remove all pending memory (uncommitted nodes of cancelled
        /// tasks; lead or human only). Committed nodes stay.
        #[arg(long)]
        prune: bool,
        #[command(flatten)]
        who: crate::AgentArg,
    },
    /// Remove a pending memory node: an uncommitted node of a cancelled task
    /// that you do not want committed (lead or human only). A unique id
    /// prefix will do. Committed nodes are superseded or retracted instead.
    Drop {
        /// Node ids (or unique prefixes).
        #[arg(required = true)]
        ids: Vec<String>,
        #[command(flatten)]
        who: crate::AgentArg,
    },
    /// Add a node. With --agent / $JG_AGENT it belongs to the agent's current
    /// task and is committed with it; without, it is yours to commit.
    Add {
        /// fact | decision | convention | gotcha | module | retracted
        #[arg(long)]
        kind: String,
        #[arg(long, allow_hyphen_values = true)]
        title: String,
        /// Short text and why.
        #[arg(long, allow_hyphen_values = true)]
        body: String,
        /// Paths or globs the node is about (repeat or comma separate).
        #[arg(long, value_delimiter = ',')]
        about: Vec<String>,
        /// Related node ids.
        #[arg(long = "link", value_delimiter = ',')]
        links: Vec<String>,
        /// Ids of nodes this one replaces.
        #[arg(long, value_delimiter = ',')]
        supersedes: Vec<String>,
        #[command(flatten)]
        who: crate::AgentArg,
    },
}

/// Kind glyph for lists (CLI and board).
pub fn kind_glyph(kind: &str) -> &'static str {
    match kind {
        "decision" => "◆",
        "gotcha" => "▲",
        "convention" => "≡",
        "module" => "■",
        "fact" => "●",
        MEMORY_RETRACTED => "✗",
        _ => "·",
    }
}

fn kind_color(kind: &str, s: &str) -> String {
    match kind {
        "decision" => cyan(s),
        "gotcha" => yellow(s),
        "convention" => blue(s),
        "module" => magenta(s),
        "fact" => green(s),
        _ => dim(s),
    }
}

/// "worker-1 · t3 · main" (missing parts left out; "human" when no agent).
pub fn by_text(b: &MemBy) -> String {
    let mut parts = vec![b.agent.clone().unwrap_or_else(|| "human".into())];
    parts.extend(b.task.clone());
    parts.extend(b.branch.clone());
    parts.join(" · ")
}

fn created_secs(n: &MemNode) -> Option<i64> {
    memory::ulid_ms(&n.id).map(|ms| (ms / 1000) as i64)
}

fn line(n: &MemNode, short: &HashMap<String, String>, w: usize, prefix: &str) -> String {
    let id = short.get(&n.id).cloned().unwrap_or_else(|| n.id.clone());
    let about = if n.about.is_empty() {
        "—".to_string()
    } else {
        n.about.join(" ")
    };
    let title_w = w.saturating_sub(70).clamp(20, 60);
    format!(
        "{prefix}{} {} {}  {}  {}  {}  {}",
        kind_color(&n.kind, kind_glyph(&n.kind)),
        kind_color(&n.kind, &pad(&n.kind, 10)),
        bold(&pad(&trunc(&n.title, title_w), title_w)),
        pad(&trunc(&about, 22), 22),
        dim(&pad(&trunc(&by_text(&n.by), 22), 22)),
        dim(&id),
        dim(&created_secs(n).map(ago).unwrap_or_default()),
    )
}

fn shorts(g: &Graph) -> HashMap<String, String> {
    memory::short_ids(g.nodes.keys().map(String::as_str), 8)
}

pub fn run(p: &Project, cmd: MemoryCmd, json: bool) -> anyhow::Result<i32> {
    let l = &p.ledger;
    match cmd {
        MemoryCmd::List { all, path } => {
            let g = l.memory_graph()?;
            let mut nodes: Vec<&MemNode> = if all {
                g.nodes.values().rev().collect()
            } else {
                g.live()
            };
            if let Some(pa) = path.as_deref() {
                nodes.retain(|n| memory::about_matches(&n.about, pa));
            }
            if json {
                let v: Vec<_> = nodes
                    .iter()
                    .map(|n| {
                        let mut v = serde_json::to_value(n).unwrap_or_default();
                        v["head"] = json!(g.is_head(&n.id));
                        v
                    })
                    .collect();
                print_json(&v);
                return Ok(0);
            }
            if nodes.is_empty() {
                println!(
                    "{}",
                    dim("no project memory yet: agents add it with task_done learnings")
                );
                return Ok(0);
            }
            let short = shorts(&g);
            let w = term_width();
            for n in &nodes {
                let mark = if g.is_head(&n.id) { "" } else { "  " };
                println!("{}", line(n, &short, w, mark));
            }
            println!(
                "{}",
                dim(&format!(
                    "{} node(s){}; `jonggrang memory show <id>` for one",
                    nodes.len(),
                    if all { "" } else { " current" }
                ))
            );
            Ok(0)
        }
        MemoryCmd::Show { id } => {
            let v = l.mem_get(&id)?;
            if json {
                print_json(&v);
                return Ok(0);
            }
            let g = l.memory_graph()?;
            let short = shorts(&g);
            let n = &v.node;
            println!(
                "{} {}  {}",
                kind_color(&n.kind, kind_glyph(&n.kind)),
                kind_color(&n.kind, &n.kind),
                bold(&n.title)
            );
            let kv = |k: &str, val: String| println!("    {} {val}", dim(&format!("{k:<9}")));
            kv("id", n.id.clone());
            if !n.about.is_empty() {
                kv("about", n.about.join("  "));
            }
            kv("by", by_text(&n.by));
            kv(
                "created",
                format!(
                    "{}{}",
                    n.created,
                    created_secs(n)
                        .map(|s| dim(&format!(" ({} ago)", ago(s))))
                        .unwrap_or_default()
                ),
            );
            let state = if v.head {
                green("current")
            } else if v.superseded_by.len() > 1 {
                red(&format!(
                    "superseded by {} (fork: run `jonggrang memory doctor`)",
                    v.superseded_by.join(", ")
                ))
            } else {
                yellow(&format!("superseded by {}", v.superseded_by.join(", ")))
            };
            kv("state", state);
            kv("file", memory::node_rel(&n.id));
            let rel = |x: &MemNode| {
                format!(
                    "{} {} {}",
                    kind_color(&x.kind, kind_glyph(&x.kind)),
                    dim(short.get(&x.id).map(String::as_str).unwrap_or(&x.id)),
                    x.title
                )
            };
            for (i, x) in v.links.iter().enumerate() {
                kv(if i == 0 { "links" } else { "" }, rel(x));
            }
            for (i, x) in v.chain.iter().enumerate() {
                kv(if i == 0 { "replaces" } else { "" }, rel(x));
            }
            println!();
            for b in n.body.lines() {
                println!("    {b}");
            }
            Ok(0)
        }
        MemoryCmd::Search { query, path, limit } => {
            let q = query.join(" ");
            let q = q.trim();
            if q.is_empty() && path.is_none() {
                bail!("give a query and/or --path");
            }
            let hits = l.mem_search((!q.is_empty()).then_some(q), path.as_deref(), limit)?;
            if json {
                print_json(&hits);
                return Ok(0);
            }
            if hits.is_empty() {
                println!("{}", dim("no memory nodes match"));
                return Ok(0);
            }
            let g = l.memory_graph()?;
            let short = shorts(&g);
            let w = term_width();
            for h in &hits {
                let pre = if h.via.is_some() { "  ↳ " } else { "" };
                println!("{}", line(&h.node, &short, w, pre));
            }
            Ok(0)
        }
        MemoryCmd::Doctor { prune, who } => {
            if prune {
                crate::identity::require_lead(p, who.agent, "memory doctor --prune")?;
            }
            doctor(p, prune, json)
        }
        MemoryCmd::Drop { ids, who } => {
            crate::identity::require_lead(p, who.agent, "memory drop")?;
            let mut dropped = Vec::new();
            for id in &ids {
                dropped.push(p.ledger.drop_pending_memory(id)?);
            }
            if json {
                print_json(&json!({ "dropped": dropped }));
            } else {
                for id in &dropped {
                    println!(
                        "{} dropped pending memory node {}",
                        green("✔"),
                        dim(&memory::node_rel(id))
                    );
                }
            }
            Ok(0)
        }
        MemoryCmd::Add {
            kind,
            title,
            body,
            about,
            links,
            supersedes,
            who,
        } => {
            let by = match agent_opt(who.agent) {
                Some(a) => {
                    let t = l.current_task(&a)?.with_context(|| {
                        format!("{a} has no current task: memory from an agent is committed with its task, so claim one first")
                    })?;
                    MemBy {
                        agent: Some(a),
                        task: Some(t.id),
                        branch: None,
                    }
                }
                None => MemBy::default(),
            };
            let nodes = l.mem_add(
                &by,
                &[Learning {
                    kind,
                    title,
                    body,
                    about,
                    links,
                    supersedes,
                }],
            )?;
            if json {
                print_json(&nodes);
                return Ok(0);
            }
            for n in &nodes {
                let then = match &by.task {
                    Some(t) => format!("committed with task {t} when it is done"),
                    None => "commit it with your change".into(),
                };
                println!(
                    "{} {} {}  {}  {}",
                    green("+"),
                    kind_color(&n.kind, kind_glyph(&n.kind)),
                    bold(&n.title),
                    dim(&memory::node_rel(&n.id)),
                    dim(&format!("({then})"))
                );
            }
            Ok(0)
        }
    }
}

fn doctor(p: &Project, prune: bool, json: bool) -> anyhow::Result<i32> {
    // Lead or human only (checked by the caller): pending memory is what a
    // cancelled task learned, waiting for the task that replaces it.
    let pruned = if prune {
        p.ledger.prune_cancelled_memory(None)?
    } else {
        Vec::new()
    };
    if !json && prune {
        if pruned.is_empty() {
            println!("{}", dim("no uncommitted nodes of cancelled tasks"));
        } else {
            println!(
                "{} removed {} uncommitted node(s) of cancelled tasks: {}",
                green("✔"),
                pruned.len(),
                pruned.join(", ")
            );
        }
    }
    // Make sure the index matches the files, then check the files themselves.
    p.ledger.mem_sync()?;
    let pending = p.ledger.pending_memory()?;
    let d = memory::doctor(&p.root);
    let fts = p.ledger.mem_fts();
    if json {
        let mut v = serde_json::to_value(&d)?;
        v["ok"] = json!(d.ok());
        v["fts"] = json!(fts);
        if prune {
            v["pruned"] = json!(pruned);
        }
        v["pending"] = json!(pending
            .iter()
            .map(|(n, t, r)| json!({ "id": n, "task": t, "replaced_by": r }))
            .collect::<Vec<_>>());
        print_json(&v);
        return Ok(if d.ok() { 0 } else { 1 });
    }
    let g = p.ledger.memory_graph()?;
    let short = shorts(&g);
    let s = |id: &str| short.get(id).cloned().unwrap_or_else(|| id.to_string());
    let title = |id: &str| {
        g.get(id)
            .map(|n| format!("{:?}", n.title))
            .unwrap_or_default()
    };
    println!(
        "{} memory: {} node(s), {} current  {}",
        if d.ok() { green("✔") } else { yellow("!") },
        d.nodes,
        d.heads,
        dim(&format!(
            "({}, index {})",
            memory::NODES_DIR,
            if fts { "fts5" } else { "substring" }
        ))
    );
    for (node, task, repl) in &pending {
        let to = match repl {
            Some(r) => format!("committed with {r}"),
            None => "committed by the next task about its paths".into(),
        };
        println!(
            "{} pending: {} {} of cancelled task {task}: {}",
            yellow("·"),
            bold(&s(node)),
            title(node),
            dim(&format!("{to}; drop: jonggrang memory drop {}", s(node)))
        );
    }
    for (node, heads) in &d.forks {
        let hs: Vec<String> = heads
            .iter()
            .map(|h| {
                let br = g
                    .get(h)
                    .and_then(|n| n.by.branch.clone())
                    .map(|b| format!(" ({b})"))
                    .unwrap_or_default();
                format!("{}{br}", s(h))
            })
            .collect();
        println!(
            "{} fork: {} {} has {} current versions: {}",
            red("✗"),
            bold(&s(node)),
            title(node),
            heads.len(),
            hs.join(", ")
        );
        println!(
            "    {}",
            dim(&format!(
                "resolve: jonggrang memory add --kind <kind> --title … --body … --supersedes {}",
                heads.iter().map(|h| s(h)).collect::<Vec<_>>().join(",")
            ))
        );
    }
    for (from, to) in &d.dangling {
        println!(
            "{} dangling: {} {} refers to {} (not on this branch)",
            yellow("!"),
            bold(&s(from)),
            title(from),
            to
        );
    }
    for (f, e) in &d.bad_files {
        println!("{} bad file {}/{f}: {e}", red("✗"), memory::NODES_DIR);
    }
    if d.ignored {
        println!(
            "{} {} is git-ignored, so memory is not committed: run `jonggrang up --no-start` (it ignores `/.jonggrang/*` but keeps `!/.jonggrang/memory/`)",
            red("✗"),
            memory::MEMORY_DIR
        );
    }
    Ok(if d.ok() { 0 } else { 1 })
}
