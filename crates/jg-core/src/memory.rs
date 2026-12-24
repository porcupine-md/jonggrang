//! Project memory graph: what agents learned, as files committed with the
//! code. See docs/architecture.md "Project memory".
//!
//! One node per file, `.jonggrang/memory/nodes/<ULID>.md` (YAML frontmatter +
//! markdown body). Nodes are never edited: a revision is a new node that
//! `supersedes` the old one, a tombstone is a `retracted` node. Two branches
//! that each add nodes therefore never touch the same file and always merge
//! cleanly. The local index (tables in `state.db`) is derived and rebuilt
//! whenever the listing of the nodes directory changes.
use crate::glob;
use jg_proto::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Root-relative directory holding the node files.
pub const NODES_DIR: &str = ".jonggrang/memory/nodes";
/// Root-relative memory directory (the part of `.jonggrang/` that is committed).
pub const MEMORY_DIR: &str = ".jonggrang/memory";

pub const MAX_TITLE: usize = 120;
pub const MAX_BODY: usize = 2000;
pub const MAX_REFS: usize = 20;
/// Default size of the context attached when an agent claims a task.
pub const CONTEXT_CHARS: usize = 1500;

pub fn nodes_dir(root: &Path) -> PathBuf {
    root.join(NODES_DIR)
}

/// Root-relative path of a node file.
pub fn node_rel(id: &str) -> String {
    format!("{NODES_DIR}/{id}.md")
}

/// Is `rel` (root-relative, normalised) inside the memory directory?
pub fn is_memory_path(rel: &str) -> bool {
    rel == MEMORY_DIR || rel.starts_with(&format!("{MEMORY_DIR}/"))
}

// ───────────────────────────── ULID ─────────────────────────────

const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

fn random_u128() -> u128 {
    use std::io::Read;
    let mut b = [0u8; 16];
    if std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .is_ok()
    {
        return u128::from_le_bytes(b);
    }
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
    );
    h.write_u32(std::process::id());
    let a = h.finish();
    h.write_u64(a);
    ((a as u128) << 64) | h.finish() as u128
}

/// Encode a 48-bit millisecond time and 80 random bits as a ULID.
pub fn ulid_from(ms: u64, rand80: u128) -> String {
    let v: u128 = ((ms as u128 & 0xFFFF_FFFF_FFFF) << 80) | (rand80 & ((1u128 << 80) - 1));
    (0..26)
        .rev()
        .map(|i| CROCKFORD[((v >> (i * 5)) & 31) as usize] as char)
        .collect()
}

/// A new ULID; strictly increasing within this process.
pub fn new_ulid() -> String {
    static LAST: std::sync::Mutex<(u64, u128)> = std::sync::Mutex::new((0, 0));
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mut last = LAST.lock().unwrap_or_else(|p| p.into_inner());
    // Strictly increasing time (a logical clock when called twice in one
    // ms), fresh randomness: ids of one batch differ in their time prefix,
    // so short prefixes stay unique.
    let ms = ms.max(last.0 + 1);
    let r = random_u128() >> 48;
    *last = (ms, r);
    ulid_from(ms, r)
}

/// Creation time (unix ms) encoded in a ULID.
pub fn ulid_ms(id: &str) -> Option<u64> {
    if !valid_id(id) {
        return None;
    }
    id.bytes().take(10).try_fold(0u64, |acc, b| {
        let v = CROCKFORD.iter().position(|c| *c == b)? as u64;
        Some(acc << 5 | v)
    })
}

/// Shortest prefix of each id (at least `min` chars) that no other id shares.
pub fn short_ids<'a>(
    ids: impl IntoIterator<Item = &'a str>,
    min: usize,
) -> HashMap<String, String> {
    let mut v: Vec<&str> = ids.into_iter().collect();
    v.sort_unstable();
    v.dedup();
    let common = |a: &str, b: &str| a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    let mut out = HashMap::new();
    for (i, id) in v.iter().enumerate() {
        let mut need = min;
        if i > 0 {
            need = need.max(common(id, v[i - 1]) + 1);
        }
        if i + 1 < v.len() {
            need = need.max(common(id, v[i + 1]) + 1);
        }
        out.insert(id.to_string(), id.chars().take(need).collect());
    }
    out
}

/// 26 Crockford base32 chars, first one `0`-`7`.
pub fn valid_id(s: &str) -> bool {
    s.len() == 26 && s.bytes().all(|b| CROCKFORD.contains(&b)) && s.as_bytes()[0] <= b'7'
}

/// RFC 3339 UTC for unix seconds.
pub fn rfc3339(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

// ───────────────────────────── file format ─────────────────────────────

#[derive(Serialize, Deserialize)]
struct Front {
    id: String,
    kind: String,
    title: String,
    #[serde(default)]
    about: Vec<String>,
    #[serde(default)]
    links: Vec<String>,
    #[serde(default)]
    supersedes: Vec<String>,
    #[serde(default)]
    by: MemBy,
    #[serde(default)]
    created: String,
}

/// The node file: `---`, YAML frontmatter, `---`, blank line, body.
pub fn render(n: &MemNode) -> String {
    let front = Front {
        id: n.id.clone(),
        kind: n.kind.clone(),
        title: n.title.clone(),
        about: n.about.clone(),
        links: n.links.clone(),
        supersedes: n.supersedes.clone(),
        by: n.by.clone(),
        created: n.created.clone(),
    };
    let yaml = serde_yaml::to_string(&front).unwrap_or_default();
    format!("---\n{yaml}---\n\n{}\n", n.body.trim())
}

/// Parse a node file (see [`render`]).
pub fn parse(text: &str) -> Result<MemNode> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let rest = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
        .ok_or_else(|| Error::Invalid("node file must start with `---` frontmatter".into()))?;
    let (yaml, body) = match rest.find("\n---") {
        Some(i) => {
            let after = &rest[i + 4..];
            let body = after
                .strip_prefix('\n')
                .or_else(|| after.strip_prefix("\r\n"))
                .unwrap_or(after);
            (&rest[..i + 1], body)
        }
        None => return Err(Error::Invalid("frontmatter is not closed by `---`".into())),
    };
    let f: Front =
        serde_yaml::from_str(yaml).map_err(|e| Error::Invalid(format!("frontmatter: {e}")))?;
    if !valid_id(&f.id) {
        return Err(Error::Invalid(format!("id {:?} is not a ULID", f.id)));
    }
    Ok(MemNode {
        id: f.id,
        kind: f.kind,
        title: f.title,
        about: f.about,
        links: f.links,
        supersedes: f.supersedes,
        by: f.by,
        created: f.created,
        body: body.trim().to_string(),
    })
}

/// Node files in the nodes directory, sorted, and a signature of the listing
/// (names, sizes, mtimes): the index is rebuilt when it changes.
pub fn scan(root: &Path) -> (String, Vec<PathBuf>) {
    let dir = nodes_dir(root);
    let mut files: Vec<(String, u64, i128)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".md") {
                continue;
            }
            let (len, mt) = e
                .metadata()
                .map(|m| {
                    let mt = m
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_nanos() as i128)
                        .unwrap_or(0);
                    (m.len(), mt)
                })
                .unwrap_or((0, 0));
            files.push((name, len, mt));
        }
    }
    files.sort();
    // FNV-1a 64.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (n, l, m) in &files {
        for b in n
            .bytes()
            .chain(l.to_le_bytes())
            .chain(m.to_le_bytes())
            .chain([0u8])
        {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    let sig = format!("{}:{h:016x}", files.len());
    (
        sig,
        files.into_iter().map(|(n, _, _)| dir.join(n)).collect(),
    )
}

/// Read and parse every node file. Bad files are returned as (file, error);
/// a file whose name is not `<id>.md` counts as bad.
pub fn load_files(files: &[PathBuf]) -> (Vec<MemNode>, Vec<(String, String)>) {
    let mut ok = Vec::new();
    let mut bad = Vec::new();
    for f in files {
        let name = f
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let r = std::fs::read_to_string(f)
            .map_err(|e| Error::Other(format!("read: {e}")))
            .and_then(|t| parse(&t));
        match r {
            Ok(n) if name == format!("{}.md", n.id) => ok.push(n),
            Ok(n) => bad.push((name, format!("file name does not match id {}", n.id))),
            Err(e) => bad.push((name, e.to_string())),
        }
    }
    (ok, bad)
}

// ───────────────────────────── graph ─────────────────────────────

/// All nodes with their supersede and link edges.
#[derive(Debug, Default, Clone)]
pub struct Graph {
    pub nodes: BTreeMap<String, MemNode>,
    superseded_by: HashMap<String, Vec<String>>,
    linked_from: HashMap<String, Vec<String>>,
}

impl Graph {
    pub fn new(nodes: Vec<MemNode>) -> Graph {
        let mut g = Graph::default();
        for n in nodes {
            g.nodes.insert(n.id.clone(), n);
        }
        for n in g.nodes.values() {
            for s in &n.supersedes {
                g.superseded_by
                    .entry(s.clone())
                    .or_default()
                    .push(n.id.clone());
            }
            for l in &n.links {
                g.linked_from
                    .entry(l.clone())
                    .or_default()
                    .push(n.id.clone());
            }
        }
        g
    }

    pub fn get(&self, id: &str) -> Option<&MemNode> {
        self.nodes.get(id)
    }

    /// Exact id, or a unique (case-insensitive) prefix of at least 4 chars.
    pub fn resolve(&self, id: &str) -> Result<&MemNode> {
        let up = id.trim().to_ascii_uppercase();
        if let Some(n) = self.nodes.get(&up) {
            return Ok(n);
        }
        if up.len() >= 4 {
            let m: Vec<&MemNode> = self
                .nodes
                .range(up.clone()..)
                .take_while(|(k, _)| k.starts_with(&up))
                .map(|(_, n)| n)
                .collect();
            match m.len() {
                1 => return Ok(m[0]),
                0 => {}
                n => {
                    return Err(Error::Invalid(format!(
                        "memory id prefix {id} matches {n} nodes; give more characters"
                    )))
                }
            }
        }
        Err(Error::NotFound(format!("memory node {id}")))
    }

    pub fn superseded_by(&self, id: &str) -> &[String] {
        self.superseded_by.get(id).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Not superseded by any existing node.
    pub fn is_head(&self, id: &str) -> bool {
        self.superseded_by(id).is_empty()
    }

    /// Head nodes that are not tombstones, newest first.
    pub fn live(&self) -> Vec<&MemNode> {
        self.nodes
            .values()
            .rev()
            .filter(|n| self.is_head(&n.id) && n.kind != MEMORY_RETRACTED)
            .collect()
    }

    /// The heads reachable from `id` through `superseded_by` (itself if head).
    pub fn heads_of(&self, id: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut seen = HashSet::new();
        let mut todo = vec![id.to_string()];
        while let Some(x) = todo.pop() {
            if !seen.insert(x.clone()) {
                continue;
            }
            let next = self.superseded_by(&x);
            if next.is_empty() {
                if self.nodes.contains_key(&x) {
                    out.insert(x);
                }
            } else {
                todo.extend(next.iter().cloned());
            }
        }
        out
    }

    /// Forks: a node superseded directly by two or more nodes whose lines end
    /// in two or more different heads (typically one revision per branch,
    /// merged). Resolve by adding a node that supersedes all those heads.
    pub fn forks(&self) -> Vec<(String, Vec<String>)> {
        let mut out = Vec::new();
        for (id, by) in &self.superseded_by {
            if by.len() < 2 || !self.nodes.contains_key(id) {
                continue;
            }
            let heads = self.heads_of(id);
            if heads.len() >= 2 {
                out.push((id.clone(), heads.into_iter().collect()));
            }
        }
        out.sort();
        out
    }

    /// Older versions `id` replaces, transitively, newest first.
    pub fn chain(&self, id: &str) -> Vec<&MemNode> {
        let mut seen = HashSet::new();
        let mut todo: Vec<String> = self
            .get(id)
            .map(|n| n.supersedes.clone())
            .unwrap_or_default();
        let mut out = Vec::new();
        while let Some(x) = todo.pop() {
            if !seen.insert(x.clone()) {
                continue;
            }
            if let Some(n) = self.get(&x) {
                todo.extend(n.supersedes.iter().cloned());
                out.push(n);
            }
        }
        out.sort_by(|a, b| b.id.cmp(&a.id));
        out
    }

    /// Live 1-hop neighbours: nodes `id` links to (followed to their current
    /// heads) and live nodes linking to `id`.
    pub fn neighbours(&self, id: &str) -> Vec<&MemNode> {
        let mut ids = BTreeSet::new();
        if let Some(n) = self.get(id) {
            for l in &n.links {
                ids.extend(self.heads_of(l));
            }
        }
        for f in self.linked_from.get(id).into_iter().flatten() {
            ids.insert(f.clone());
        }
        ids.remove(id);
        ids.iter()
            .filter_map(|i| self.get(i))
            .filter(|n| self.is_head(&n.id) && n.kind != MEMORY_RETRACTED)
            .collect()
    }

    /// All 1-hop neighbours, live or not (for `mem_get`).
    pub fn all_links(&self, id: &str) -> Vec<&MemNode> {
        let mut ids = BTreeSet::new();
        if let Some(n) = self.get(id) {
            ids.extend(n.links.iter().cloned());
        }
        ids.extend(self.linked_from.get(id).into_iter().flatten().cloned());
        ids.remove(id);
        ids.iter().filter_map(|i| self.get(i)).collect()
    }

    /// Links and supersedes pointing at ids that do not exist: (from, to).
    pub fn dangling(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for n in self.nodes.values() {
            for r in n.links.iter().chain(&n.supersedes) {
                if !self.nodes.contains_key(r) {
                    out.push((n.id.clone(), r.clone()));
                }
            }
        }
        out
    }
}

/// Does any `about` path/glob overlap `target` (a path or glob)?
pub fn about_matches(about: &[String], target: &str) -> bool {
    let t = glob::normalize(target);
    !t.is_empty() && about.iter().any(|a| glob::overlap(a, &t))
}

const KIND_ORDER: &[&str] = &["gotcha", "convention", "decision", "module", "fact"];

fn kind_rank(k: &str) -> usize {
    KIND_ORDER
        .iter()
        .position(|x| *x == k)
        .unwrap_or(KIND_ORDER.len())
}

fn one_line(s: &str, max: usize) -> String {
    let flat: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        let cut: String = flat.chars().take(max.saturating_sub(1)).collect();
        format!("{}…", cut.trim_end())
    }
}

/// Live nodes whose `about` overlaps one of `paths`, most important first
/// (gotcha, convention, decision, module, fact; newest first within a kind),
/// then their live 1-hop neighbours (with the id they hang off).
pub fn relevant<'g>(g: &'g Graph, paths: &[String]) -> Vec<(&'g MemNode, Option<String>)> {
    let mut hits: Vec<&MemNode> = g
        .live()
        .into_iter()
        .filter(|n| paths.iter().any(|p| about_matches(&n.about, p)))
        .collect();
    hits.sort_by(|a, b| {
        kind_rank(&a.kind)
            .cmp(&kind_rank(&b.kind))
            .then(b.id.cmp(&a.id))
    });
    let mut seen: HashSet<&str> = hits.iter().map(|n| n.id.as_str()).collect();
    let mut out: Vec<(&MemNode, Option<String>)> = hits.iter().map(|n| (*n, None)).collect();
    for h in &hits {
        for nb in g.neighbours(&h.id) {
            if seen.insert(nb.id.as_str()) {
                out.push((nb, Some(h.id.clone())));
            }
        }
    }
    out
}

/// The text attached when an agent claims a task: at most `max_chars`.
pub fn context_text(g: &Graph, paths: &[String], max_chars: usize) -> Option<String> {
    if paths.is_empty() {
        return None;
    }
    let rel = relevant(g, paths);
    if rel.is_empty() {
        return None;
    }
    let mut s = String::from(
        "Project memory for these paths (learned by earlier tasks; mem_get <id> for details):\n",
    );
    let total = rel.len();
    let mut shown = 0;
    for (n, via) in &rel {
        let about = if n.about.is_empty() {
            String::new()
        } else {
            format!(" ({})", one_line(&n.about.join(", "), 60))
        };
        let pre = if via.is_some() { "  ↳ linked " } else { "- " };
        let line = format!(
            "{pre}{}: {} [{}]{about}: {}\n",
            n.kind,
            one_line(&n.title, 80),
            n.id,
            one_line(&n.body, 180)
        );
        if s.chars().count() + line.chars().count() + 60 > max_chars && shown > 0 {
            break;
        }
        s.push_str(&line);
        shown += 1;
    }
    if shown < total {
        s.push_str(&format!(
            "… {} more: mem_search with a path to see them.\n",
            total - shown
        ));
    }
    Some(s.trim_end().to_string())
}

// ───────────────────────────── validation ─────────────────────────────

fn refs(g: &Graph, what: &str, list: &[String]) -> Result<Vec<String>> {
    if list.len() > MAX_REFS {
        return Err(Error::Invalid(format!(
            "at most {MAX_REFS} {what} per node"
        )));
    }
    let mut out = Vec::new();
    for r in list {
        let n = g.resolve(r).map_err(|e| match e {
            Error::Invalid(m) | Error::NotFound(m) => Error::Invalid(format!("{what}: {m}")),
            e => e,
        })?;
        if !out.contains(&n.id) {
            out.push(n.id.clone());
        }
    }
    Ok(out)
}

/// Check one learning against the graph; returns it normalised (trimmed,
/// globs normalised, ids resolved from prefixes). `secret` reports
/// secret-looking text.
pub fn validate(
    g: &Graph,
    l: &Learning,
    secret: &dyn Fn(&str) -> Option<&'static str>,
) -> Result<Learning> {
    let kind = l.kind.trim().to_ascii_lowercase();
    if !MEMORY_KINDS.contains(&kind.as_str()) && kind != MEMORY_RETRACTED {
        return Err(Error::Invalid(format!(
            "kind {:?} is not one of {}, {MEMORY_RETRACTED}",
            l.kind,
            MEMORY_KINDS.join(", ")
        )));
    }
    let title = l.title.trim().to_string();
    if title.is_empty() || title.contains('\n') || title.chars().count() > MAX_TITLE {
        return Err(Error::Invalid(format!(
            "title must be one non-empty line of at most {MAX_TITLE} characters"
        )));
    }
    let body = l.body.trim().to_string();
    if body.is_empty() || body.chars().count() > MAX_BODY {
        return Err(Error::Invalid(format!(
            "{title:?}: body must be non-empty and at most {MAX_BODY} characters (short text + why)"
        )));
    }
    if l.about.len() > MAX_REFS {
        return Err(Error::Invalid(format!(
            "{title:?}: at most {MAX_REFS} about paths"
        )));
    }
    let mut about = Vec::new();
    for a in &l.about {
        let a = glob::normalize(a);
        if a.is_empty() {
            continue;
        }
        if a.starts_with('/') || a.split('/').any(|c| c == "..") {
            return Err(Error::Invalid(format!(
                "{title:?}: about `{a}` must be relative to the project root"
            )));
        }
        glob::validate(&a)?;
        if !about.contains(&a) {
            about.push(a);
        }
    }
    let links = refs(g, "links", &l.links)?;
    let supersedes = refs(g, "supersedes", &l.supersedes)?;
    for s in &supersedes {
        let by = g.superseded_by(s);
        if !by.is_empty() {
            return Err(Error::Invalid(format!(
                "{title:?}: node {s} is already superseded by {}; supersede the current version instead",
                by.join(", ")
            )));
        }
    }
    if kind == MEMORY_RETRACTED && supersedes.is_empty() {
        return Err(Error::Invalid(format!(
            "{title:?}: a retracted node must supersede the node(s) it retracts"
        )));
    }
    let all = format!("{title}\n{body}\n{}", about.join("\n"));
    if let Some(what) = secret(&all) {
        return Err(Error::Refused(format!(
            "{title:?}: looks like it contains a {what}; project memory is committed to git, so never put secrets in it"
        )));
    }
    Ok(Learning {
        kind,
        title,
        body,
        about,
        links,
        supersedes,
    })
}

/// Validate a whole batch: count cap, each learning, and no node superseded
/// twice within the batch (that would create a fork).
pub fn validate_all(
    g: &Graph,
    ls: &[Learning],
    secret: &dyn Fn(&str) -> Option<&'static str>,
) -> Result<Vec<Learning>> {
    if ls.len() > MAX_LEARNINGS {
        return Err(Error::Invalid(format!(
            "at most {MAX_LEARNINGS} learnings at once (got {}); keep the ones others must know",
            ls.len()
        )));
    }
    let mut out = Vec::with_capacity(ls.len());
    let mut sup = HashSet::new();
    for (i, l) in ls.iter().enumerate() {
        let v = validate(g, l, secret).map_err(|e| match e {
            Error::Invalid(m) => Error::Invalid(format!("learning #{}: {m}", i + 1)),
            Error::Refused(m) => Error::Refused(format!("learning #{}: {m}", i + 1)),
            e => e,
        })?;
        for s in &v.supersedes {
            if !sup.insert(s.clone()) {
                return Err(Error::Invalid(format!(
                    "learning #{}: node {s} is superseded twice in one call",
                    i + 1
                )));
            }
        }
        out.push(v);
    }
    Ok(out)
}

/// Problems in the memory directory (`jonggrang memory doctor`).
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct Doctor {
    pub nodes: usize,
    pub heads: usize,
    /// (file, error)
    pub bad_files: Vec<(String, String)>,
    /// (node, heads that supersede it on different lines)
    pub forks: Vec<(String, Vec<String>)>,
    /// (from, missing id)
    pub dangling: Vec<(String, String)>,
    /// The memory directory is git-ignored: nodes would not be committed.
    pub ignored: bool,
}

impl Doctor {
    pub fn ok(&self) -> bool {
        self.bad_files.is_empty()
            && self.forks.is_empty()
            && self.dangling.is_empty()
            && !self.ignored
    }
}

/// Check the node files directly (not the index).
pub fn doctor(root: &Path) -> Doctor {
    let (_, files) = scan(root);
    let (nodes, bad) = load_files(&files);
    let g = Graph::new(nodes);
    let probe = format!("{NODES_DIR}/probe.md");
    let ignored = crate::gate::is_work_tree(root)
        && std::process::Command::new("git")
            .args(["check-ignore", "-q", "--no-index", "--", &probe])
            .current_dir(root)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    Doctor {
        nodes: g.nodes.len(),
        heads: g.live().len(),
        bad_files: bad,
        forks: g.forks(),
        dangling: g.dangling(),
        ignored,
    }
}

/// Current branch name, None when detached or not a git work tree.
pub fn branch(root: &Path) -> Option<String> {
    let o = std::process::Command::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(root)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let b = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (o.status.success() && !b.is_empty() && b != "HEAD").then_some(b)
}

/// Write `n` to its file atomically (temp file + rename). Never overwrites.
pub fn write_node(root: &Path, n: &MemNode) -> Result<String> {
    let dir = nodes_dir(root);
    std::fs::create_dir_all(&dir)
        .map_err(|e| Error::Other(format!("create {}: {e}", dir.display())))?;
    let rel = node_rel(&n.id);
    let path = root.join(&rel);
    if path.exists() {
        return Err(Error::Conflict(format!("{rel} already exists")));
    }
    let tmp = dir.join(format!(".{}.tmp", n.id));
    std::fs::write(&tmp, render(n))
        .and_then(|_| std::fs::rename(&tmp, &path))
        .map_err(|e| Error::Other(format!("write {rel}: {e}")))?;
    Ok(rel)
}

/// Text search over `nodes` without FTS: nodes containing any token
/// (case-insensitive) in title, body or about; ranked by how many tokens hit,
/// title hits counting double.
pub fn substring_rank<'a>(nodes: &[&'a MemNode], tokens: &[String]) -> Vec<&'a MemNode> {
    let mut scored: Vec<(usize, &MemNode)> = nodes
        .iter()
        .filter_map(|n| {
            let title = n.title.to_lowercase();
            let rest = format!("{}\n{}", n.body, n.about.join(" ")).to_lowercase();
            let s: usize = tokens
                .iter()
                .map(|t| 2 * usize::from(title.contains(t)) + usize::from(rest.contains(t)))
                .sum();
            (s > 0).then_some((s, *n))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.id.cmp(&a.1.id)));
    scored.into_iter().map(|(_, n)| n).collect()
}

/// Lower-case word tokens of a query.
pub fn tokens(q: &str) -> Vec<String> {
    q.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|t| !t.is_empty())
        .map(str::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, kind: &str, title: &str, about: &[&str]) -> MemNode {
        MemNode {
            id: id.into(),
            kind: kind.into(),
            title: title.into(),
            about: about.iter().map(|s| s.to_string()).collect(),
            created: "2026-12-22T00:00:00Z".into(),
            body: format!("{title} because reasons"),
            ..Default::default()
        }
    }

    fn id(n: u64) -> String {
        ulid_from(1_700_000_000_000 + n, n as u128)
    }

    #[test]
    fn ulid_shape_and_order() {
        let a = new_ulid();
        let b = new_ulid();
        assert!(valid_id(&a) && valid_id(&b), "{a} {b}");
        assert!(a < b, "monotonic: {a} {b}");
        assert_eq!(ulid_from(0, 0), "00000000000000000000000000");
        assert!(!valid_id("8ZZZZZZZZZZZZZZZZZZZZZZZZZ"));
        assert!(!valid_id("01ARZ3NDEKTSV4RRFFQ69G5FAI")); // I is not Crockford
        assert!(id(1) < id(2));
        assert_eq!(ulid_ms(&id(5)), Some(1_700_000_000_005));
        assert_eq!(ulid_ms("nope"), None);
        let (x, y, z) = (id(1), id(2), ulid_from(1_700_000_000_001, 7));
        let s = short_ids([x.as_str(), y.as_str(), z.as_str()], 8);
        assert_eq!(s[&y].len(), 10);
        assert!(s[&x].len() > 10 && x.starts_with(&s[&x]) && !z.starts_with(&s[&x]));
    }

    #[test]
    fn rfc3339_dates() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339(1_798_000_000), "2026-12-23T04:26:40Z");
    }

    #[test]
    fn render_parse_roundtrip() {
        let mut n = node(
            &id(1),
            "decision",
            "Store todos in SQLite",
            &["src/todos/**"],
        );
        n.links = vec![id(0)];
        n.by = MemBy {
            agent: Some("worker-1".into()),
            task: Some("t3".into()),
            branch: Some("feat/x".into()),
        };
        n.body = "Use SQLite.\n\nWhy: one file, no server: 'quotes' and \"dq\" ok.".into();
        let text = render(&n);
        assert!(text.starts_with("---\nid: "), "{text}");
        assert!(text.contains("\n---\n\nUse SQLite."), "{text}");
        assert_eq!(parse(&text).unwrap(), n);
        // A body containing `---` lines survives.
        n.body = "a\n---\nb".into();
        assert_eq!(parse(&render(&n)).unwrap(), n);
        assert!(parse("no frontmatter").is_err());
        assert!(parse("---\nid: x\nkind: fact\ntitle: t\n---\nb").is_err());
    }

    #[test]
    fn heads_supersede_forks_and_tombstones() {
        let (a, b, c, d, r) = (id(1), id(2), id(3), id(4), id(5));
        let na = node(&a, "fact", "A", &["src/**"]);
        let mut nb = node(&b, "fact", "B on main", &["src/**"]);
        nb.supersedes = vec![a.clone()];
        let mut nc = node(&c, "fact", "C on feature", &["src/**"]);
        nc.supersedes = vec![a.clone()];
        let g = Graph::new(vec![na.clone(), nb.clone(), nc.clone()]);
        assert!(!g.is_head(&a) && g.is_head(&b) && g.is_head(&c));
        assert_eq!(g.forks(), vec![(a.clone(), vec![b.clone(), c.clone()])]);
        assert_eq!(g.live().len(), 2);
        assert_eq!(g.chain(&b)[0].id, a);
        // Resolution supersedes both heads: no fork any more.
        let mut nd = node(&d, "fact", "D merged", &["src/**"]);
        nd.supersedes = vec![b.clone(), c.clone()];
        let g = Graph::new(vec![na.clone(), nb.clone(), nc.clone(), nd.clone()]);
        assert!(g.forks().is_empty());
        assert_eq!(g.live().iter().map(|n| &n.id).collect::<Vec<_>>(), vec![&d]);
        assert_eq!(g.chain(&d).len(), 3);
        // Retraction hides the line.
        let mut nr = node(&r, MEMORY_RETRACTED, "wrong", &[]);
        nr.supersedes = vec![d.clone()];
        let g = Graph::new(vec![na, nb, nc, nd, nr]);
        assert!(g.live().is_empty());
        assert!(g.dangling().is_empty());
    }

    #[test]
    fn path_matching_and_neighbours() {
        let (a, b, c, d) = (id(1), id(2), id(3), id(4));
        let na = node(&a, "decision", "todo store", &["src/todos/**"]);
        let mut nb = node(&b, "gotcha", "api quirk", &["src/api/handler.rs"]);
        nb.links = vec![a.clone()];
        let nc = node(&c, "fact", "docs", &["docs/*.md"]);
        let mut nd = node(&d, "convention", "errors", &["src/**/*.rs"]);
        nd.links = vec![c.clone()];
        let g = Graph::new(vec![na, nb, nc, nd]);
        assert!(about_matches(&["src/todos/**".into()], "src/todos/x.rs"));
        assert!(about_matches(&["src/todos/x.rs".into()], "src/todos/**"));
        assert!(!about_matches(&["src/todos/**".into()], "src/api/**"));
        assert!(about_matches(&["docs/*.md".into()], "docs/a.md"));
        assert!(!about_matches(&["docs/*.md".into()], "src/**"));
        let rel = relevant(&g, &["src/api/**".into()]);
        let ids: Vec<(&str, Option<&str>)> = rel
            .iter()
            .map(|(n, v)| (n.id.as_str(), v.as_deref()))
            .collect();
        // gotcha first, convention next, then the 1-hop neighbours.
        assert_eq!(
            ids,
            vec![
                (b.as_str(), None),
                (d.as_str(), None),
                (a.as_str(), Some(b.as_str())),
                (c.as_str(), Some(d.as_str())),
            ]
        );
        let t = context_text(&g, &["src/api/**".into()], CONTEXT_CHARS).unwrap();
        assert!(t.starts_with("Project memory for these paths"), "{t}");
        assert!(t.contains(&format!("gotcha: api quirk [{b}]")), "{t}");
        assert!(t.contains("↳ linked decision: todo store"), "{t}");
        assert!(context_text(&g, &["web/**".into()], CONTEXT_CHARS).is_none());
        assert!(context_text(&g, &[], CONTEXT_CHARS).is_none());
        // Compact: a small budget keeps the first line and counts the rest.
        let t = context_text(&g, &["src/api/**".into()], 200).unwrap();
        assert!(t.contains("3 more"), "{t}");
    }

    #[test]
    fn validation() {
        let a = id(1);
        let mut nb = node(&id(2), "fact", "B", &[]);
        nb.supersedes = vec![a.clone()];
        let g = Graph::new(vec![node(&a, "fact", "A", &[]), nb]);
        let none = |_: &str| None;
        let l = |kind: &str, title: &str| Learning {
            kind: kind.into(),
            title: title.into(),
            body: "because".into(),
            ..Default::default()
        };
        assert!(validate(&g, &l("decision", "ok"), &none).is_ok());
        assert!(validate(&g, &l("diary", "x"), &none).is_err());
        assert!(validate(&g, &l("fact", ""), &none).is_err());
        assert!(validate(&g, &l("fact", "a\nb"), &none).is_err());
        let mut x = l("fact", "x");
        x.about = vec!["../etc".into()];
        assert!(validate(&g, &x, &none).is_err());
        x.about = vec!["./src//a.rs".into()];
        assert_eq!(validate(&g, &x, &none).unwrap().about, vec!["src/a.rs"]);
        let mut x = l("fact", "x");
        x.links = vec!["01NOPE".into()];
        assert!(validate(&g, &x, &none).is_err());
        x.links = vec![a[..10].to_lowercase()]; // unique prefix, any case
        assert_eq!(validate(&g, &x, &none).unwrap().links, vec![a.clone()]);
        let mut x = l("fact", "x");
        x.supersedes = vec![a.clone()]; // already superseded by B
        assert!(validate(&g, &x, &none)
            .unwrap_err()
            .to_string()
            .contains("already superseded"));
        assert!(validate(&g, &l("retracted", "gone"), &none).is_err());
        let secret = |s: &str| s.contains("AKIA").then_some("AWS key");
        let mut x = l("fact", "x");
        x.body = "key AKIA...".into();
        assert!(matches!(validate(&g, &x, &secret), Err(Error::Refused(_))));
        let six = vec![l("fact", "x"); MAX_LEARNINGS + 1];
        assert!(validate_all(&g, &six, &none).is_err());
        let mut y = l("fact", "y");
        y.supersedes = vec![id(2)];
        assert!(validate_all(&g, &[y.clone(), y], &none).is_err());
    }

    #[test]
    fn scan_signature_changes_with_listing() {
        let d = tempfile::tempdir().unwrap();
        let (s0, f0) = scan(d.path());
        assert!(f0.is_empty());
        let n = node(&id(1), "fact", "A", &[]);
        write_node(d.path(), &n).unwrap();
        let (s1, f1) = scan(d.path());
        assert_ne!(s0, s1);
        assert_eq!(f1.len(), 1);
        assert!(write_node(d.path(), &n).is_err(), "never overwrites");
        std::fs::write(nodes_dir(d.path()).join("junk.md"), "nope").unwrap();
        let (s2, f2) = scan(d.path());
        assert_ne!(s1, s2);
        let (ok, bad) = load_files(&f2);
        assert_eq!(ok, vec![n]);
        assert_eq!(bad.len(), 1);
    }

    #[test]
    fn substring_search() {
        let a = node(&id(1), "fact", "SQLite store", &[]);
        let b = node(&id(2), "fact", "other", &["src/sqlite.rs"]);
        let c = node(&id(3), "fact", "unrelated", &[]);
        let all = vec![&a, &b, &c];
        let r = substring_rank(&all, &tokens("sqlite!"));
        assert_eq!(
            r.iter().map(|n| &n.title).collect::<Vec<_>>(),
            ["SQLite store", "other"]
        );
    }
}
