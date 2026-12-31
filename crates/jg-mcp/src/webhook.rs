//! Opt-in push webhook on needs-you events (docs/notifications.md#webhook).
//!
//! The `operator.webhook` block of the global team file names a URL and a
//! secret. On a needs-you event (task blocked, done or failed, a confirm
//! waiting, a program status blocked/error) one JSON payload is POSTed to
//! the URL, signed with HMAC-SHA256 over `<timestamp>.<body>`. Delivery
//! runs on its own thread with a per-attempt timeout and retries with
//! backoff: the caller never waits. Payloads carry ids, states and
//! redacted titles only: no reasons, messages, output or arguments.
//!
//! `http://` URLs are sent with std's TCP stream; `https://` through
//! `curl` (its config on stdin, so neither the URL nor the body is on the
//! command line). No third-party service or crate is bundled.
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Every event kind, in the docs' order.
pub const EVENTS: &[&str] = &[
    "task.blocked",
    "task.done",
    "task.failed",
    "confirm.pending",
    "program.blocked",
    "program.error",
];

/// The payload's format version.
pub const PAYLOAD_VERSION: u64 = 1;
/// Signature header: `sha256=<hex>`.
pub const SIGNATURE_HEADER: &str = "X-Jonggrang-Signature";
pub const TIMESTAMP_HEADER: &str = "X-Jonggrang-Timestamp";
pub const EVENT_HEADER: &str = "X-Jonggrang-Event";
pub const DELIVERY_HEADER: &str = "X-Jonggrang-Delivery";

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);
const DEFAULT_RETRIES: u32 = 3;
const MAX_RETRIES: u32 = 10;
const MAX_BACKOFF: Duration = Duration::from_secs(60);
/// Deliveries in flight at once; more are dropped (never queued forever).
const MAX_IN_FLIGHT: usize = 16;
/// A redacted title is cut to this many characters.
const TITLE_MAX: usize = 120;

/// The resolved `operator.webhook` block.
#[derive(Clone, PartialEq)]
pub struct WebhookConfig {
    pub url: String,
    /// The HMAC key (`secret`, or the variable named by `secret_env`).
    pub secret: String,
    /// Per attempt.
    pub timeout: Duration,
    /// Attempts after the first.
    pub retries: u32,
    /// The wait before the first retry; doubled each time (at most 60 s).
    pub backoff: Duration,
    /// Kinds sent; all of [`EVENTS`] by default.
    pub events: Vec<String>,
}

impl std::fmt::Debug for WebhookConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebhookConfig")
            .field("url", &self.url)
            .field("secret", &"<redacted>")
            .field("timeout", &self.timeout)
            .field("retries", &self.retries)
            .field("events", &self.events)
            .finish()
    }
}

impl WebhookConfig {
    /// Parse the `webhook` value of the `operator:` block. `None` or null:
    /// off. `enabled: false` also turns it off. Bad values are errors.
    pub fn from_value(v: Option<&Value>) -> Result<Option<WebhookConfig>, String> {
        Self::from_value_env(v, &|k| std::env::var(k).ok())
    }

    /// [`WebhookConfig::from_value`] with `env` for `secret_env`.
    pub fn from_value_env(
        v: Option<&Value>,
        env: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Option<WebhookConfig>, String> {
        let o = match v {
            None | Some(Value::Null) => return Ok(None),
            Some(Value::Object(o)) => o,
            Some(_) => return Err("operator.webhook must be a mapping (url, secret, …)".into()),
        };
        match o.get("enabled") {
            None | Some(Value::Null) | Some(Value::Bool(true)) => {}
            Some(Value::Bool(false)) => return Ok(None),
            Some(_) => return Err("operator.webhook.enabled must be true or false".into()),
        }
        let url = o
            .get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .ok_or("operator.webhook.url is required (an http:// or https:// URL)")?
            .to_string();
        parse_url(&url).map_err(|e| format!("operator.webhook.url: {e}"))?;
        let secret = match (o.get("secret"), o.get("secret_env")) {
            (Some(Value::String(s)), None) => s.clone(),
            (None, Some(Value::String(name))) => {
                env(name.trim()).filter(|s| !s.is_empty()).ok_or_else(|| {
                    format!("operator.webhook.secret_env: ${} is not set", name.trim())
                })?
            }
            (Some(_), Some(_)) => {
                return Err("operator.webhook: give secret or secret_env, not both".into())
            }
            (Some(_), None) | (None, Some(_)) => {
                return Err("operator.webhook.secret / secret_env must be a string".into())
            }
            (None, None) => {
                return Err(
                    "operator.webhook needs secret (or secret_env): payloads are signed".into(),
                )
            }
        };
        if secret.len() < 16 {
            return Err("operator.webhook secret must be at least 16 characters".into());
        }
        let timeout = match o.get("timeout") {
            None | Some(Value::Null) => DEFAULT_TIMEOUT,
            Some(v) => match v.as_u64() {
                Some(n) if (1..=120).contains(&n) => Duration::from_secs(n),
                _ => {
                    return Err(
                        "operator.webhook.timeout must be a whole number of seconds, 1-120".into(),
                    )
                }
            },
        };
        let retries = match o.get("retries") {
            None | Some(Value::Null) => DEFAULT_RETRIES,
            Some(v) => match v.as_u64() {
                Some(n) if n <= MAX_RETRIES as u64 => n as u32,
                _ => return Err(format!("operator.webhook.retries must be 0-{MAX_RETRIES}")),
            },
        };
        let events = match o.get("events") {
            None | Some(Value::Null) => EVENTS.iter().map(|e| e.to_string()).collect(),
            Some(Value::Array(a)) => {
                let mut out = vec![];
                for e in a {
                    let e = e.as_str().unwrap_or_default();
                    if !EVENTS.contains(&e) {
                        return Err(format!(
                            "operator.webhook.events: unknown event `{e}`; use {}",
                            EVENTS.join(", ")
                        ));
                    }
                    out.push(e.to_string());
                }
                out
            }
            Some(_) => return Err("operator.webhook.events must be a list of event names".into()),
        };
        Ok(Some(WebhookConfig {
            url,
            secret,
            timeout,
            retries,
            backoff: Duration::from_secs(1),
            events,
        }))
    }

    pub fn wants(&self, event: &str) -> bool {
        self.events.iter().any(|e| e == event)
    }
}

// ---------------------------------------------------------------------------
// The process-wide webhook (set once by the CLI from the global team file).

static GLOBAL: OnceLock<Option<WebhookConfig>> = OnceLock::new();

thread_local! {
    static OVERRIDE: std::cell::RefCell<Option<Option<WebhookConfig>>> = const { std::cell::RefCell::new(None) };
}

/// Set the process-wide webhook (first call wins).
pub fn install(cfg: Option<WebhookConfig>) {
    let _ = GLOBAL.set(cfg);
}

/// The webhook in force on this thread: a test override, else the
/// installed one.
pub fn current() -> Option<WebhookConfig> {
    OVERRIDE
        .with(|o| o.borrow().clone())
        .unwrap_or_else(|| GLOBAL.get().cloned().flatten())
}

/// Tests: use `cfg` on this thread (`None` clears the override).
#[cfg(test)]
pub(crate) fn set_override(cfg: Option<Option<WebhookConfig>>) {
    OVERRIDE.with(|o| *o.borrow_mut() = cfg);
}

// ---------------------------------------------------------------------------
// Payloads.

/// A title made safe to send: known secret shapes redacted, control
/// characters dropped, cut to [`TITLE_MAX`] characters.
pub fn safe_title(text: &str) -> String {
    let red = jg_hook::security::redact(text);
    let one: String = red
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let one = one.trim();
    if one.chars().count() > TITLE_MAX {
        let mut cut: String = one.chars().take(TITLE_MAX - 1).collect();
        cut.push('…');
        cut
    } else {
        one.to_string()
    }
}

/// The project part of a payload: its root and name (the last component).
pub fn project_of(root: &std::path::Path) -> Value {
    let name = root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    json!({"root": root.display().to_string(), "name": name})
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

static SEQ: AtomicUsize = AtomicUsize::new(0);

/// A delivery id unique enough per host: `<ms>-<pid>-<n>`.
fn delivery_id() -> String {
    format!(
        "{:x}-{:x}-{}",
        now_ms(),
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    )
}

/// The full payload of `event` with `data` (an object: task, project,
/// agent, …) merged in.
pub fn payload(event: &str, data: Value) -> Value {
    let mut p = json!({
        "version": PAYLOAD_VERSION,
        "id": delivery_id(),
        "event": event,
        "at_ms": now_ms(),
    });
    if let (Value::Object(p), Value::Object(d)) = (&mut p, data) {
        for (k, v) in d {
            p.entry(k).or_insert(v);
        }
    }
    p
}

// ---------------------------------------------------------------------------
// Sending.

static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

/// The outcome of one delivery's attempts (for tests and the log).
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub attempts: u32,
    /// The last HTTP status, if any reply came.
    pub status: Option<u16>,
    pub error: Option<String>,
}

impl Outcome {
    pub fn ok(&self) -> bool {
        self.status.is_some_and(|s| (200..300).contains(&s))
    }
}

/// Send `event` with the installed webhook, if any and it wants the kind.
/// Returns at once; delivery runs on a thread.
pub fn notify(event: &str, data: Value) {
    if let Some(cfg) = current() {
        notify_with(&cfg, event, data, None);
    }
}

/// Send `event` through `cfg` on a thread. `done` gets the outcome.
pub fn notify_with(
    cfg: &WebhookConfig,
    event: &str,
    data: Value,
    done: Option<Box<dyn FnOnce(Outcome) + Send>>,
) {
    if !cfg.wants(event) {
        return;
    }
    if IN_FLIGHT.fetch_add(1, Ordering::SeqCst) >= MAX_IN_FLIGHT {
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
        eprintln!("jonggrang webhook: {event} dropped ({MAX_IN_FLIGHT} deliveries in flight)");
        return;
    }
    let cfg = cfg.clone();
    let body = payload(event, data);
    let spawned = std::thread::Builder::new()
        .name("jg-webhook".into())
        .spawn(move || {
            let out = deliver(&cfg, &body);
            IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
            if !out.ok() {
                eprintln!(
                    "jonggrang webhook: {} not delivered after {} attempt(s): {}",
                    body["event"].as_str().unwrap_or(""),
                    out.attempts,
                    out.error.as_deref().unwrap_or("non-2xx reply")
                );
            }
            if let Some(f) = done {
                f(out);
            }
        });
    if spawned.is_err() {
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Deliver `payload` now, with retries (blocks: call from a thread).
/// 2xx is success; 4xx other than 408/429 is final; the rest is retried
/// after `backoff`, doubled each time.
pub fn deliver(cfg: &WebhookConfig, payload: &Value) -> Outcome {
    let body = serde_json::to_string(payload).unwrap_or_default();
    let event = payload["event"].as_str().unwrap_or("").to_string();
    let id = payload["id"].as_str().unwrap_or("").to_string();
    let mut wait = cfg.backoff;
    let mut out = Outcome {
        attempts: 0,
        status: None,
        error: None,
    };
    for attempt in 0..=cfg.retries {
        if attempt > 0 {
            std::thread::sleep(wait);
            wait = (wait * 2).min(MAX_BACKOFF);
        }
        out.attempts = attempt + 1;
        let ts = (now_ms() / 1000).to_string();
        let sig = signature(&cfg.secret, &ts, &body);
        let headers = [
            ("Content-Type", "application/json".to_string()),
            (
                "User-Agent",
                format!("jonggrang/{}", env!("CARGO_PKG_VERSION")),
            ),
            (EVENT_HEADER, event.clone()),
            (DELIVERY_HEADER, id.clone()),
            (TIMESTAMP_HEADER, ts),
            (SIGNATURE_HEADER, sig),
        ];
        match post(&cfg.url, &headers, &body, cfg.timeout) {
            Ok(status) => {
                out.status = Some(status);
                out.error = None;
                if (200..300).contains(&status) {
                    return out;
                }
                if (400..500).contains(&status) && status != 408 && status != 429 {
                    out.error = Some(format!("HTTP {status}"));
                    return out;
                }
                out.error = Some(format!("HTTP {status}"));
            }
            Err(e) => {
                out.status = None;
                out.error = Some(e);
            }
        }
    }
    out
}

/// `sha256=<hex HMAC-SHA256(secret, "<ts>.<body>")>`.
pub fn signature(secret: &str, ts: &str, body: &str) -> String {
    let mut msg = Vec::with_capacity(ts.len() + 1 + body.len());
    msg.extend_from_slice(ts.as_bytes());
    msg.push(b'.');
    msg.extend_from_slice(body.as_bytes());
    format!("sha256={}", hex(&hmac_sha256(secret.as_bytes(), &msg)))
}

struct Url {
    https: bool,
    host: String,
    port: u16,
    path: String,
}

fn parse_url(url: &str) -> Result<Url, String> {
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("must start with http:// or https://".into());
    };
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("must not contain spaces".into());
    }
    let (auth, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if auth.contains('@') {
        return Err("put credentials in secret, not in the URL".into());
    }
    let (host, port) = if let Some(v6) = auth.strip_prefix('[') {
        let end = v6.find(']').ok_or("bad IPv6 host")?;
        let port = v6[end + 1..].strip_prefix(':');
        (format!("[{}]", &v6[..end]), port)
    } else {
        match auth.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), Some(p)),
            None => (auth.to_string(), None),
        }
    };
    if host.is_empty() || host == "[]" {
        return Err("has no host".into());
    }
    let port = match port {
        Some(p) => p.parse::<u16>().map_err(|_| format!("bad port `{p}`"))?,
        None if https => 443,
        None => 80,
    };
    Ok(Url {
        https,
        host,
        port,
        path: path.to_string(),
    })
}

/// POST `body` to `url`; the HTTP status.
fn post(
    url: &str,
    headers: &[(&str, String)],
    body: &str,
    timeout: Duration,
) -> Result<u16, String> {
    let u = parse_url(url)?;
    if u.https {
        post_curl(url, headers, body, timeout)
    } else {
        post_plain(&u, headers, body, timeout)
    }
}

fn post_plain(
    u: &Url,
    headers: &[(&str, String)],
    body: &str,
    timeout: Duration,
) -> Result<u16, String> {
    use std::net::ToSocketAddrs;
    let host = u.host.trim_start_matches('[').trim_end_matches(']');
    let addrs: Vec<_> = (host, u.port)
        .to_socket_addrs()
        .map_err(|e| format!("resolve {}: {e}", u.host))?
        .collect();
    let mut last = format!("{}: no address", u.host);
    let mut stream = None;
    for a in addrs {
        match std::net::TcpStream::connect_timeout(&a, timeout) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last = format!("connect {a}: {e}"),
        }
    }
    let mut s = stream.ok_or(last)?;
    let _ = s.set_read_timeout(Some(timeout));
    let _ = s.set_write_timeout(Some(timeout));
    let host_hdr = if u.port == 80 {
        u.host.clone()
    } else {
        format!("{}:{}", u.host, u.port)
    };
    let mut req = format!(
        "POST {} HTTP/1.1\r\nHost: {host_hdr}\r\nContent-Length: {}\r\nConnection: close\r\n",
        u.path,
        body.len()
    );
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    req.push_str(body);
    s.write_all(req.as_bytes())
        .map_err(|e| format!("send: {e}"))?;
    let mut head = Vec::new();
    let mut buf = [0u8; 512];
    while !head.windows(2).any(|w| w == b"\r\n") && head.len() < 8192 {
        let n = s.read(&mut buf).map_err(|e| format!("read: {e}"))?;
        if n == 0 {
            break;
        }
        head.extend_from_slice(&buf[..n]);
    }
    let line = String::from_utf8_lossy(&head);
    let line = line.lines().next().unwrap_or("");
    line.split_whitespace()
        .nth(1)
        .and_then(|c| c.parse::<u16>().ok())
        .ok_or_else(|| format!("bad reply `{}`", line.chars().take(60).collect::<String>()))
}

/// A value quoted for a curl config file.
fn curl_quote(s: &str) -> String {
    let mut q = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => q.push_str("\\\\"),
            '"' => q.push_str("\\\""),
            '\n' => q.push_str("\\n"),
            '\r' => q.push_str("\\r"),
            '\t' => q.push_str("\\t"),
            c => q.push(c),
        }
    }
    q.push('"');
    q
}

fn post_curl(
    url: &str,
    headers: &[(&str, String)],
    body: &str,
    timeout: Duration,
) -> Result<u16, String> {
    let mut cfg = String::new();
    cfg.push_str(&format!("url = {}\n", curl_quote(url)));
    cfg.push_str("request = \"POST\"\n");
    for (k, v) in headers {
        cfg.push_str(&format!("header = {}\n", curl_quote(&format!("{k}: {v}"))));
    }
    cfg.push_str(&format!("data-binary = {}\n", curl_quote(body)));
    cfg.push_str(&format!("max-time = {}\n", timeout.as_secs().max(1)));
    cfg.push_str("proto = \"=https\"\n");
    cfg.push_str("output = \"/dev/null\"\n");
    cfg.push_str("write-out = \"%{http_code}\"\n");
    cfg.push_str("silent\nshow-error\n");
    let mut child = std::process::Command::new("curl")
        .args(["-K", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run curl (needed for https:// webhooks): {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(cfg.as_bytes())
            .map_err(|e| format!("curl stdin: {e}"))?;
    }
    let out = child.wait_with_output().map_err(|e| format!("curl: {e}"))?;
    let code = String::from_utf8_lossy(&out.stdout).trim().to_string();
    match code.parse::<u16>() {
        Ok(c) if c > 0 => Ok(c),
        _ => Err(format!(
            "curl: {}",
            String::from_utf8_lossy(&out.stderr)
                .lines()
                .next()
                .unwrap_or("failed")
        )),
    }
}

// ---------------------------------------------------------------------------
// SHA-256 and HMAC (FIPS 180-4, RFC 2104), so no crypto crate is needed.

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 64];
        for (i, c) in block.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 32];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&sha256(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Vec::with_capacity(64 + msg.len());
    inner.extend(k.iter().map(|b| b ^ 0x36));
    inner.extend_from_slice(msg);
    let ih = sha256(&inner);
    let mut outer = Vec::with_capacity(96);
    outer.extend(k.iter().map(|b| b ^ 0x5c));
    outer.extend_from_slice(&ih);
    sha256(&outer)
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

// ---------------------------------------------------------------------------
// Program-status dedupe: several polls (or connections in one process) see
// the same change once.

static PROGRAM_SEEN: OnceLock<Mutex<std::collections::HashMap<String, String>>> = OnceLock::new();

/// From a `pane.program_status_changed` event: send program.blocked /
/// program.error when the new state is one of those and it was not sent
/// for this pane already (each change once per process). The pane's
/// project is the event's `project`, when set.
pub(crate) fn program_event(cfg: &WebhookConfig, ev: &Value) {
    if ev["kind"] != "pane.program_status_changed" {
        return;
    }
    let ps = &ev["program_status"];
    let state = ps["state"].as_str().unwrap_or("");
    let event = match state {
        "blocked" => "program.blocked",
        "error" => "program.error",
        _ => {
            if let Some(pane) = ev["pane"].as_str() {
                if let Some(m) = PROGRAM_SEEN.get() {
                    m.lock().unwrap().remove(pane);
                }
            }
            return;
        }
    };
    let pane = ev["pane"].as_str().unwrap_or("").to_string();
    let key = format!("{state}|{}", ps["kind"].as_str().unwrap_or(""));
    {
        let m = PROGRAM_SEEN.get_or_init(Default::default);
        let mut m = m.lock().unwrap();
        if m.get(&pane) == Some(&key) {
            return;
        }
        m.insert(pane.clone(), key);
    }
    let mut data = json!({
        "pane": pane,
        "workspace": ev["workspace"],
        "program": {
            "state": state,
            "source": ps["source"],
        },
    });
    for k in ["app", "kind"] {
        if let Some(v) = ps[k].as_str() {
            data["program"][k] = json!(safe_title(v));
        }
    }
    if let Some(root) = ev["project"].as_str().filter(|r| !r.is_empty()) {
        data["project"] = project_of(std::path::Path::new(root));
    }
    notify_with(cfg, event, data, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_vectors() {
        assert_eq!(
            hex(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(&sha256(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn hmac_rfc4231() {
        // Test case 2.
        assert_eq!(
            hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        // Test case 6: a key longer than the block.
        assert_eq!(
            hex(&hmac_sha256(
                &[0xaa; 131],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            )),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn config_parses_and_refuses_bad_values() {
        let env = |k: &str| (k == "HOOK_KEY").then(|| "0123456789abcdef0123".to_string());
        let parse = |v: Value| WebhookConfig::from_value_env(Some(&v), &env);
        assert_eq!(WebhookConfig::from_value_env(None, &env).unwrap(), None);
        assert_eq!(parse(json!({"enabled": false, "url": "x"})).unwrap(), None);
        let c = parse(json!({"url": "https://example.test/hook", "secret_env": "HOOK_KEY"}))
            .unwrap()
            .unwrap();
        assert_eq!(c.retries, DEFAULT_RETRIES);
        assert_eq!(c.timeout, DEFAULT_TIMEOUT);
        assert_eq!(c.events.len(), EVENTS.len());
        assert!(!format!("{c:?}").contains("0123456789abcdef"));
        let c = parse(
            json!({"url": "http://127.0.0.1:9/x", "secret": "s".repeat(16),
                              "timeout": 2, "retries": 0, "events": ["task.blocked"]}),
        )
        .unwrap()
        .unwrap();
        assert!(c.wants("task.blocked") && !c.wants("task.done"));
        for (bad, why) in [
            (json!({"secret": "s".repeat(16)}), "url is required"),
            (
                json!({"url": "ftp://x", "secret": "s".repeat(16)}),
                "http://",
            ),
            (
                json!({"url": "https://u:p@x/", "secret": "s".repeat(16)}),
                "credentials",
            ),
            (json!({"url": "https://x/"}), "needs secret"),
            (
                json!({"url": "https://x/", "secret": "short"}),
                "16 characters",
            ),
            (
                json!({"url": "https://x/", "secret_env": "NOPE"}),
                "not set",
            ),
            (
                json!({"url": "https://x/", "secret": "s".repeat(16), "timeout": 0}),
                "timeout",
            ),
            (
                json!({"url": "https://x/", "secret": "s".repeat(16), "retries": 99}),
                "retries",
            ),
            (
                json!({"url": "https://x/", "secret": "s".repeat(16), "events": ["nope"]}),
                "unknown event",
            ),
            (json!("https://x/"), "mapping"),
        ] {
            let e = parse(bad).unwrap_err();
            assert!(e.contains(why), "{e} (want {why})");
        }
    }

    #[test]
    fn titles_are_redacted_and_cut() {
        let t = safe_title("deploy to postgres://app:hunter2hunter2@db now\nsecond line");
        assert!(!t.contains("hunter2hunter2"), "{t}");
        assert!(!t.contains("second line"));
        let long = safe_title(&"x".repeat(500));
        assert_eq!(long.chars().count(), TITLE_MAX);
    }

    #[test]
    fn urls() {
        let u = parse_url("http://[::1]:8080/a?b").unwrap();
        assert_eq!(
            (u.host.as_str(), u.port, u.path.as_str()),
            ("[::1]", 8080, "/a?b")
        );
        let u = parse_url("https://example.test").unwrap();
        assert!(u.https && u.port == 443 && u.path == "/");
        assert!(parse_url("http://x:notaport/").is_err());
    }

    #[test]
    fn curl_config_quotes() {
        assert_eq!(curl_quote("a\"b\\c\nd"), "\"a\\\"b\\\\c\\nd\"");
    }
}
