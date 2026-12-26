//! `jonggrang bot`: a repository bot that runs as its own forge account
//! (docs/bot.md). It polls the forge for issues assigned to its login and
//! for comments that mention `@login`, checks that the author may command
//! it (write access, not the bot itself), parses the command
//! ([`command::parse`]) and hands it to a behaviour ([`handler::registry`]).
//!
//! Credentials: the bot runs gh or glab with its own config dir
//! ([`bot_cli`]: `GH_CONFIG_DIR` / `GLAB_CONFIG_DIR` =
//! `<config>/jonggrang/bot/<forge>/`, the user's own tokens removed), set
//! only on those child processes. `jonggrang bot login` runs `gh auth
//! login` / `glab auth login` there, so the token goes straight into the
//! forge CLI. Agents cannot read that dir (`jg_hook::botcreds`), and agent
//! panes never get those variables (`crate::orchestrate::SECRET_PATTERNS`).
//!
//! State: `.jonggrang/bot.json` keeps the poll cursor and the ids of
//! handled events, so a restart handles nothing twice.
use crate::forge::{self, Cli, Event, EventKind, Forge, Kind};
use anyhow::Context;
use clap::Subcommand;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

pub mod cleanup;
pub mod command;
pub mod handler;
pub mod pickup;
pub mod relay;
pub mod review;
#[cfg(test)]
mod tests;

use command::Command;
use handler::{Ctx, Handler};

/// The state file under `.jonggrang/`.
pub const STATE_FILE: &str = "bot.json";
/// Handled event ids kept (oldest dropped first).
const HANDLED_MAX: usize = 5000;
/// Each poll looks this far behind the last one, for events the forge
/// lists late; handled ids keep them from running twice.
const OVERLAP_SECS: i64 = 300;
/// The reply to a command from someone without write access.
pub const REFUSAL: &str = "only maintainers (write access) can command me.";

#[derive(Subcommand)]
pub enum BotCmd {
    /// Poll the forge and act on events: every `interval` seconds, or once
    /// with --once (tests, cron)
    Run {
        /// One poll, then exit.
        #[arg(long)]
        once: bool,
    },
    /// The bot's login, forge, last poll, cursor and active work
    Status,
    /// Log the bot account in: runs `gh auth login` (GitHub) or `glab auth
    /// login` (GitLab) with the bot's own config dir. Paste the bot's
    /// token there, nowhere else
    Login {
        /// The forge host, for GitHub Enterprise or self-managed GitLab.
        #[arg(long)]
        hostname: Option<String>,
    },
}

/// The `bot:` block of `jonggrang.yaml`. No block: the bot is off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// The bot account's login, e.g. `jonggrang-dev`.
    pub login: String,
    /// Seconds between polls.
    #[serde(default = "default_interval")]
    pub interval: u64,
    /// Review lanes a `@bot review` may ask for.
    #[serde(default = "default_lanes")]
    pub lanes: Vec<Lane>,
    /// Branch teams at once (pickup).
    #[serde(default = "default_max_teams")]
    pub max_teams: usize,
    /// Act on assigned issues and `@bot pickup` / `@bot stop`.
    #[serde(default = "yes")]
    pub pickup: bool,
    /// Act on `@bot review`.
    #[serde(default = "yes")]
    pub review: bool,
    /// Pass other mentions to a lead and post its answer.
    #[serde(default = "yes")]
    pub relay: bool,
}

/// A review lane the bot may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lane {
    Code,
    Security,
    E2e,
}

// The review handler (bot-review) reads lanes from `@bot review` words.
#[allow(dead_code)]
impl Lane {
    pub fn id(self) -> &'static str {
        match self {
            Lane::Code => "code",
            Lane::Security => "security",
            Lane::E2e => "e2e",
        }
    }
    pub fn parse(s: &str) -> Option<Lane> {
        match s {
            "code" => Some(Lane::Code),
            "security" => Some(Lane::Security),
            "e2e" => Some(Lane::E2e),
            _ => None,
        }
    }
}

fn default_interval() -> u64 {
    60
}
fn default_lanes() -> Vec<Lane> {
    vec![Lane::Code, Lane::Security]
}
fn default_max_teams() -> usize {
    2
}
fn yes() -> bool {
    true
}

impl Config {
    /// A login the forge APIs accept, an interval of 10 s or more and at
    /// least one team.
    pub fn validate(&self) -> anyhow::Result<()> {
        if !forge::safe_login(&self.login) {
            anyhow::bail!(
                "bot.login: {:?} is not a forge login (letters, digits, '-', '_', '.')",
                self.login
            );
        }
        if self.interval < 10 {
            anyhow::bail!("bot.interval: {} is below 10 seconds", self.interval);
        }
        if self.max_teams == 0 {
            anyhow::bail!("bot.max_teams: must be 1 or more");
        }
        Ok(())
    }

    /// Is the `bot:` switch `name` (`pickup`, `review`, `relay`) on?
    pub fn on(&self, name: &str) -> bool {
        match name {
            "pickup" => self.pickup,
            "review" => self.review,
            "relay" => self.relay,
            _ => false,
        }
    }
}

/// The `bot:` block of the team file in use, checked. `None`: no block.
pub fn config(root: &Path) -> anyhow::Result<Option<Config>> {
    let Some(team) = crate::team::Team::load(root)? else {
        return Ok(None);
    };
    if let Some(c) = &team.bot {
        c.validate()?;
    }
    Ok(team.bot)
}

/// `.jonggrang/bot.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// RFC 3339 start of the last poll; the next one reads from a little
    /// before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// Unix seconds of the last poll.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_poll: Option<i64>,
    /// The last poll's error, cleared by a good one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// Ids of handled events, oldest first.
    #[serde(default)]
    pub handled: Vec<String>,
    /// Threads (`issue:N`, `pr:N`) already told that only maintainers
    /// can command the bot.
    #[serde(default)]
    pub refused: Vec<String>,
    /// Each handler's own data, by handler name.
    #[serde(default)]
    pub work: BTreeMap<String, Value>,
}

impl State {
    pub fn path(root: &Path) -> PathBuf {
        root.join(".jonggrang").join(STATE_FILE)
    }

    /// The saved state, or a new one.
    pub fn read(root: &Path) -> anyhow::Result<State> {
        let p = State::path(root);
        match std::fs::read_to_string(&p) {
            Ok(s) => serde_json::from_str(&s).with_context(|| format!("read {}", p.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
            Err(e) => Err(e).with_context(|| format!("read {}", p.display())),
        }
    }

    /// Write it (to a temp file, then rename).
    pub fn save(&self, root: &Path) -> anyhow::Result<()> {
        let p = State::path(root);
        std::fs::create_dir_all(p.parent().expect("state dir"))?;
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)? + "\n")?;
        std::fs::rename(&tmp, &p).with_context(|| format!("write {}", p.display()))
    }

    pub fn was_handled(&self, id: &str) -> bool {
        self.handled.iter().any(|h| h == id)
    }

    pub fn mark(&mut self, id: &str) {
        if !self.was_handled(id) {
            self.handled.push(id.to_string());
        }
        let over = self.handled.len().saturating_sub(HANDLED_MAX);
        self.handled.drain(..over);
    }
}

/// The thread an event belongs to (`issue:N` or `pr:N`).
pub fn thread(ev: &Event) -> String {
    format!("{}:{}", if ev.pr { "pr" } else { "issue" }, ev.number)
}

/// gh or glab for the bot: its config dir
/// (`<config>/jonggrang/bot/<forge>/`) and none of the user's tokens.
pub fn bot_cli(kind: Kind) -> anyhow::Result<Cli> {
    let dir = jg_hook::botcreds::forge_dir(kind.id())
        .context("neither $XDG_CONFIG_HOME nor $HOME is set: no place for the bot's login")?;
    Ok(bot_cli_at(kind, PathBuf::from(kind.cli()), &dir))
}

/// The variables gh and glab read a token or a config dir from: removed
/// for the bot, which uses only its own config dir.
pub const FORGE_ENV: &[&str] = &[
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
    "GH_HOST",
    "GH_CONFIG_DIR",
    "GITLAB_TOKEN",
    "GITLAB_ACCESS_TOKEN",
    "OAUTH_TOKEN",
    "GITLAB_HOST",
    "GLAB_CONFIG_DIR",
];

/// [`bot_cli`] with the CLI at `bin` and the config dir `dir`.
pub fn bot_cli_at(kind: Kind, bin: PathBuf, dir: &Path) -> Cli {
    let var = match kind {
        Kind::Github => "GH_CONFIG_DIR",
        Kind::Gitlab => "GLAB_CONFIG_DIR",
    };
    Cli {
        bin,
        env: vec![(var.to_string(), dir.to_string_lossy().into_owned())],
        remove: FORGE_ENV.iter().map(|s| s.to_string()).collect(),
    }
}

/// The login `cli` is logged in as (`gh api user` / `glab api user`).
pub fn whoami(kind: Kind, cli: &Cli, root: &Path) -> anyhow::Result<String> {
    let out = forge::run_cli(cli, root, &["api", "user"])?;
    let v: Value = serde_json::from_str(out.trim()).context("parse api user")?;
    let key = match kind {
        Kind::Github => "login",
        Kind::Gitlab => "username",
    };
    v[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(String::from)
        .context("no login in api user")
}

/// Whether the bot's login works: `Ok(detail)` or `Err(why not)`.
fn login_state(kind: Kind, cli: &Cli, root: &Path, login: &str) -> Result<String, String> {
    forge::with_cli(kind, cli.clone())
        .check(root)
        .map_err(|e| format!("{e}: run `jonggrang bot login`"))?;
    match whoami(kind, cli, root) {
        Ok(me) if me.eq_ignore_ascii_case(login) => Ok("logged in".into()),
        Ok(me) => Err(format!(
            "logged in as {me}, not {login}: run `jonggrang bot login` with the bot account"
        )),
        Err(e) => Err(format!("cannot read the logged-in user ({e:#})")),
    }
}

/// `jonggrang doctor`'s bot line: (detail, ok), or `None` without a
/// `bot:` block.
pub fn doctor_line(root: &Path) -> Option<(String, bool)> {
    let cfg = match config(root) {
        Ok(Some(c)) => c,
        Ok(None) => return None,
        Err(e) => return Some((format!("{e:#}"), false)),
    };
    let kind = forge::detect(root);
    let cli = match bot_cli(kind) {
        Ok(c) => c,
        Err(e) => return Some((format!("{e:#}"), false)),
    };
    Some(doctor_detail(&cfg, kind, &cli, root))
}

fn doctor_detail(cfg: &Config, kind: Kind, cli: &Cli, root: &Path) -> (String, bool) {
    match login_state(kind, cli, root, &cfg.login) {
        Ok(d) => (format!("{} on {}, {d}", cfg.login, kind.id()), true),
        Err(why) => (format!("{} on {}: {why}", cfg.login, kind.id()), false),
    }
}

/// What one poll did, one line per event (for the log).
#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub lines: Vec<String>,
}

/// One poll: read the events since the cursor, act on the new ones, run
/// every handler's tick, move the cursor. `now` is unix seconds.
pub fn poll_once(
    root: &Path,
    fg: &dyn Forge,
    cfg: &Config,
    state: &mut State,
    handlers: &[Box<dyn Handler>],
    now: i64,
) -> anyhow::Result<Report> {
    let mut report = Report::default();
    // The first poll starts now: older comments are history, not commands.
    let since = match state
        .cursor
        .as_deref()
        .and_then(crate::report::parse_rfc3339)
    {
        Some(c) => c - OVERLAP_SECS,
        None => now,
    };
    let since = jg_core::memory::rfc3339(since);
    let events = fg.events(root, &cfg.login, Some(&since))?;
    let mut trust: HashMap<String, bool> = HashMap::new();
    for ev in events {
        if state.was_handled(&ev.id) {
            continue;
        }
        // Mark first and save: an event is handled at most once, even if
        // the bot dies while it acts.
        state.mark(&ev.id);
        state.save(root)?;
        let line = handle_event(root, fg, cfg, state, handlers, &ev, &mut trust);
        report
            .lines
            .push(format!("{} #{}: {line}", ev.id, ev.number));
        state.save(root)?;
    }
    for h in handlers {
        let mut ctx = Ctx {
            root,
            forge: fg,
            kind: fg.kind(),
            config: cfg,
            state,
        };
        if let Err(e) = h.tick(&mut ctx) {
            report.lines.push(format!("{} tick: {e:#}", h.name()));
        }
    }
    state.cursor = Some(jg_core::memory::rfc3339(now));
    state.last_poll = Some(now);
    state.last_error = None;
    state.save(root)?;
    Ok(report)
}

/// Act on one new event; a line saying what happened.
fn handle_event(
    root: &Path,
    fg: &dyn Forge,
    cfg: &Config,
    state: &mut State,
    handlers: &[Box<dyn Handler>],
    ev: &Event,
    trust: &mut HashMap<String, bool>,
) -> String {
    if ev.author.eq_ignore_ascii_case(&cfg.login) {
        return "skipped: the bot's own".into();
    }
    let cmd = match ev.kind {
        EventKind::Assigned => Command::Pickup,
        EventKind::Mention => match command::parse(&ev.body, &cfg.login) {
            Some(c) => c,
            None => return "skipped: no live mention".into(),
        },
    };
    if ev.author.is_empty() {
        return format!("skipped {}: unknown author", cmd.name());
    }
    let trusted = *trust
        .entry(ev.author.to_ascii_lowercase())
        .or_insert_with(|| fg.can_write(root, &ev.author));
    let ctx_reply = |body: &str| fg.reply(root, ev.number, ev.pr, body);
    if !trusted {
        let t = thread(ev);
        if state.refused.contains(&t) {
            return format!("ignored {} from {}: no write access", cmd.name(), ev.author);
        }
        state.refused.push(t);
        return match ctx_reply(&format!("Sorry @{}, {REFUSAL}", ev.author)) {
            Ok(()) => format!("refused {} from {}: no write access", cmd.name(), ev.author),
            Err(e) => format!(
                "refused {} from {} (reply failed: {e:#})",
                cmd.name(),
                ev.author
            ),
        };
    }
    let switch = cmd.switch();
    if !cfg.on(switch) {
        let _ = ctx_reply(&format!(
            "@{} `{}` is turned off for this bot (`bot.{switch}` in jonggrang.yaml).",
            ev.author,
            cmd.name()
        ));
        return format!("{} is off (bot.{switch})", cmd.name());
    }
    let Some(h) = handlers.iter().find(|h| h.handles(&cmd)) else {
        return format!("no handler for {}", cmd.name());
    };
    let mut ctx = Ctx {
        root,
        forge: fg,
        kind: fg.kind(),
        config: cfg,
        state,
    };
    match h.handle(&mut ctx, ev, &cmd) {
        Ok(()) => format!("{} from {} → {}", cmd.name(), ev.author, h.name()),
        Err(e) => format!(
            "{} from {} → {} failed: {e:#}",
            cmd.name(),
            ev.author,
            h.name()
        ),
    }
}

pub fn run(root: &Path, cmd: BotCmd, json: bool) -> anyhow::Result<i32> {
    match cmd {
        BotCmd::Run { once } => run_cmd(root, once, json),
        BotCmd::Status => status_cmd(root, json),
        BotCmd::Login { hostname } => login_cmd(root, hostname.as_deref()),
    }
}

fn need_config(root: &Path) -> anyhow::Result<Config> {
    config(root)?.context(
        "no `bot:` block in jonggrang.yaml: add one with `login: <bot account>` (see docs/bot.md)",
    )
}

/// An exclusive lock on `.jonggrang/bot.lock` while the bot runs, so two
/// bots never handle the same event.
fn lock(root: &Path) -> anyhow::Result<std::fs::File> {
    use std::os::unix::io::AsRawFd;
    let p = root.join(".jonggrang").join("bot.lock");
    std::fs::create_dir_all(p.parent().expect("lock dir"))?;
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&p)?;
    // SAFETY: flock on a file descriptor we own.
    let rc = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc != 0 {
        anyhow::bail!("another `jonggrang bot run` is running in this project");
    }
    Ok(f)
}

fn run_cmd(root: &Path, once: bool, json: bool) -> anyhow::Result<i32> {
    let cfg = need_config(root)?;
    let _lock = lock(root)?;
    let kind = forge::detect(root);
    let cli = bot_cli(kind)?;
    if let Err(why) = login_state(kind, &cli, root, &cfg.login) {
        anyhow::bail!("bot {} on {}: {why}", cfg.login, kind.id());
    }
    let fg = forge::with_cli(kind, cli);
    let handlers = handler::registry();
    if !json {
        println!(
            "bot {} on {}: polling every {}s{}",
            cfg.login,
            kind.id(),
            cfg.interval,
            if once { " (once)" } else { "" }
        );
    }
    loop {
        let mut state = State::read(root)?;
        let now = crate::style::now();
        let code = match poll_once(root, &*fg, &cfg, &mut state, &handlers, now) {
            Ok(r) => {
                if json {
                    crate::task::print_json(&r);
                } else {
                    for l in &r.lines {
                        println!("{l}");
                    }
                }
                0
            }
            Err(e) => {
                let msg = format!("{e:#}");
                eprintln!("bot: poll failed: {msg}");
                state.last_error = Some(msg);
                state.last_poll = Some(now);
                state.save(root)?;
                1
            }
        };
        if once {
            return Ok(code);
        }
        std::thread::sleep(std::time::Duration::from_secs(cfg.interval));
    }
}

fn status_cmd(root: &Path, json: bool) -> anyhow::Result<i32> {
    let cfg = config(root)?;
    let state = State::read(root)?;
    let kind = forge::detect(root);
    let login = cfg.as_ref().map(|c| {
        bot_cli(kind)
            .map_err(|e| format!("{e:#}"))
            .and_then(|cli| login_state(kind, &cli, root, &c.login))
    });
    let handlers = handler::registry();
    let work: Vec<String> = handlers.iter().flat_map(|h| h.status(&state)).collect();
    if json {
        crate::task::print_json(&serde_json::json!({
            "config": cfg,
            "forge": kind.id(),
            "login": login.as_ref().map(|r| match r {
                Ok(d) => serde_json::json!({"ok": true, "detail": d}),
                Err(e) => serde_json::json!({"ok": false, "detail": e}),
            }),
            "state": state,
            "work": work,
        }));
        return Ok(0);
    }
    let Some(cfg) = cfg else {
        println!("bot: off (no `bot:` block in jonggrang.yaml, see docs/bot.md)");
        return Ok(0);
    };
    let on: Vec<&str> = ["pickup", "review", "relay"]
        .into_iter()
        .filter(|s| cfg.on(s))
        .collect();
    println!("login     {} on {}", cfg.login, kind.id());
    match login.expect("config is set") {
        Ok(d) => println!("account   {d}"),
        Err(e) => println!("account   {e}"),
    }
    println!(
        "does      {}",
        if on.is_empty() {
            "nothing (pickup, review and relay are off)".to_string()
        } else {
            on.join(", ")
        }
    );
    let when = state
        .last_poll
        .map(crate::style::ago)
        .unwrap_or_else(|| "never".into());
    println!("last poll {when}");
    if let Some(e) = &state.last_error {
        println!("error     {e}");
    }
    println!(
        "cursor    {}",
        state
            .cursor
            .as_deref()
            .unwrap_or("none (the first poll starts now)")
    );
    println!("handled   {} events", state.handled.len());
    if work.is_empty() {
        println!("work      none");
    } else {
        println!("work");
        for w in work {
            println!("  {w}");
        }
    }
    Ok(0)
}

fn login_cmd(root: &Path, hostname: Option<&str>) -> anyhow::Result<i32> {
    use std::os::unix::fs::PermissionsExt;
    let kind = forge::detect(root);
    let dir = jg_hook::botcreds::forge_dir(kind.id())
        .context("neither $XDG_CONFIG_HOME nor $HOME is set: no place for the bot's login")?;
    std::fs::create_dir_all(&dir)?;
    // Only the user may read the bot's login.
    for d in [dir.parent().expect("bot dir"), dir.as_path()] {
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700))?;
    }
    let cli = bot_cli(kind)?;
    println!(
        "Logging the bot account in with {} (config in {}).\n\
         Paste the bot's token into {} when it asks. Never paste it anywhere else:\n\
         not into jonggrang, a chat or a file in the repository.",
        kind.cli(),
        dir.display(),
        kind.cli()
    );
    let mut c = cli.command();
    c.args(["auth", "login"]).current_dir(root);
    if let Some(h) = hostname {
        c.args(["--hostname", h]);
    }
    let st = c
        .status()
        .with_context(|| format!("run {} auth login", kind.cli()))?;
    Ok(st.code().unwrap_or(1))
}
