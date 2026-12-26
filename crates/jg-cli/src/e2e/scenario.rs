//! Scenario files (`e2e/*.yaml`): what a sandbox starts with and the steps
//! run against it. The format is documented in README.md, "End-to-end tests".
use anyhow::{bail, Context};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One scenario file.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    /// Defaults to the file stem.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// May run with a real harness (`--real claude|pi`).
    #[serde(default)]
    pub real_ok: bool,
    /// A known product bug: a failure is reported as XFAIL (not a FAIL).
    #[serde(default)]
    pub known_fail: Option<String>,
    /// Whole-scenario limit in seconds (default 120).
    #[serde(default)]
    pub timeout: Option<u64>,
    /// Source globs this scenario exercises: the e2e review lane runs it
    /// for a task whose commit touches a matching path.
    #[serde(default)]
    pub covers: Vec<String>,
    /// Checks run before anything else: a failing one SKIPs the scenario.
    #[serde(default)]
    pub requires: Vec<Require>,
    /// Environment for every step (values may use `${E2E_ID}` and the
    /// other sandbox variables).
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Files written into the sandbox repository before its first commit.
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    #[serde(default)]
    pub steps: Vec<Step>,
    /// Steps run after `steps`, always (also after a failure or timeout),
    /// best effort: their failures are reported but never fail the scenario.
    #[serde(default)]
    pub teardown: Vec<Step>,
    #[serde(skip)]
    pub path: PathBuf,
}

/// A precondition: `run` must exit 0, else the scenario is skipped with
/// `reason`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Require {
    pub run: String,
    pub reason: String,
}

/// One step. Exactly one action field (`run`, `spawn`, `wait`, `pane`,
/// `task`, `agent`, `lease`, `layout`) is set; the rest qualify it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// Label shown in reports (default: the action).
    #[serde(default)]
    pub name: Option<String>,

    /// `sh -c` once; checked against `exit` / `expect` / `not_expect`.
    #[serde(default)]
    pub run: Option<String>,
    /// `sh -c` in the background, killed at teardown (output in
    /// `$E2E_RECORDS/spawn-<n>.log`).
    #[serde(default)]
    pub spawn: Option<String>,
    /// `sh -c` again and again until it exits as expected and `expect`
    /// matches, or `timeout`.
    #[serde(default)]
    pub wait: Option<String>,
    /// Poll a pane's screen until `expect` matches.
    #[serde(default)]
    pub pane: Option<PaneSel>,
    /// Poll a task until its status is `status`.
    #[serde(default)]
    pub task: Option<TaskCheck>,
    /// Poll an agent in the ledger.
    #[serde(default)]
    pub agent: Option<AgentCheck>,
    /// Poll the lease table.
    #[serde(default)]
    pub lease: Option<LeaseCheck>,
    /// Poll the candi layout of the team's workspace.
    #[serde(default)]
    pub layout: Option<LayoutCheck>,

    /// Run as this agent (name in the ledger): `JG_AGENT` is its id.
    #[serde(default, rename = "as")]
    pub as_agent: Option<String>,
    /// Expected exit code (default 0); `any` accepts every code.
    #[serde(default)]
    pub exit: Option<ExitSpec>,
    /// Regex that must match (stdout + stderr for commands, the screen for `pane`).
    #[serde(default)]
    pub expect: Option<String>,
    /// Regex that must not match.
    #[serde(default)]
    pub not_expect: Option<String>,
    /// Text fed on stdin (`run` only).
    #[serde(default)]
    pub stdin: Option<String>,
    /// Extra environment for this step's command.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Seconds (default 30).
    #[serde(default)]
    pub timeout: Option<u64>,
    /// Save the regex's first capture group (of `expect`) as `${NAME}` for
    /// later steps (also exported as `$NAME`).
    #[serde(default)]
    pub save: Option<String>,
    /// `fake`: only with the fake harness. `real`: only under `--real`
    /// (in a `real_ok` scenario). Unset: always.
    #[serde(default)]
    pub only: Option<String>,
}

impl Step {
    /// Whether this step runs: `real` is true under `--real`.
    pub fn runs(&self, real: bool) -> bool {
        match self.only.as_deref() {
            Some("fake") => !real,
            Some("real") => real,
            _ => true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum ExitSpec {
    Code(i32),
    Word(String),
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaneSel {
    /// An agent's pane (by ledger name).
    #[serde(default)]
    pub agent: Option<String>,
    /// The first pane of a tab (by label) in the team's workspace.
    #[serde(default)]
    pub tab: Option<String>,
    /// A pane id (after `${VAR}` substitution).
    #[serde(default)]
    pub id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskCheck {
    pub id: String,
    pub status: String,
    #[serde(default)]
    pub assignee: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentCheck {
    pub name: String,
    /// Status regex (e.g. `gone`, `^(idle|working)$`).
    #[serde(default)]
    pub status: Option<String>,
    /// false: the agent must not be registered.
    #[serde(default)]
    pub present: Option<bool>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeaseCheck {
    pub glob: String,
    /// The task holding it; `none` (or omitted with `held: false`) for free.
    #[serde(default)]
    pub task: Option<String>,
    #[serde(default)]
    pub held: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayoutCheck {
    /// The team workspace's tab labels, exactly and in order.
    #[serde(default)]
    pub tabs: Option<Vec<String>>,
    /// Labels that must exist (any order, others allowed).
    #[serde(default)]
    pub has_tabs: Vec<String>,
    /// Labels that must not exist.
    #[serde(default)]
    pub no_tabs: Vec<String>,
    /// agent name -> label of the tab its pane is in.
    #[serde(default)]
    pub agents: BTreeMap<String, String>,
    /// tab label -> number of panes in it.
    #[serde(default)]
    pub panes: BTreeMap<String, usize>,
}

impl Step {
    /// The action's name, for reports and validation.
    pub fn action(&self) -> &'static str {
        let set = self.actions();
        set.first().copied().unwrap_or("none")
    }

    fn actions(&self) -> Vec<&'static str> {
        let mut v = Vec::new();
        if self.run.is_some() {
            v.push("run");
        }
        if self.spawn.is_some() {
            v.push("spawn");
        }
        if self.wait.is_some() {
            v.push("wait");
        }
        if self.pane.is_some() {
            v.push("pane");
        }
        if self.task.is_some() {
            v.push("task");
        }
        if self.agent.is_some() {
            v.push("agent");
        }
        if self.lease.is_some() {
            v.push("lease");
        }
        if self.layout.is_some() {
            v.push("layout");
        }
        v
    }

    /// One line describing the step.
    pub fn label(&self) -> String {
        if let Some(n) = &self.name {
            return n.clone();
        }
        let s = match self.action() {
            "run" => self.run.clone().unwrap_or_default(),
            "spawn" => format!("spawn {}", self.spawn.clone().unwrap_or_default()),
            "wait" => format!("wait {}", self.wait.clone().unwrap_or_default()),
            "pane" => {
                let p = self.pane.clone().unwrap_or_default();
                let which = p
                    .agent
                    .map(|a| format!("agent {a}"))
                    .or(p.tab.map(|t| format!("tab {t}")))
                    .or(p.id)
                    .unwrap_or_default();
                format!("pane {which} =~ /{}/", self.expect.as_deref().unwrap_or(""))
            }
            "task" => {
                let t = self.task.as_ref().unwrap();
                format!("task {} is {}", t.id, t.status)
            }
            "agent" => format!("agent {}", self.agent.as_ref().unwrap().name),
            "lease" => format!("lease {}", self.lease.as_ref().unwrap().glob),
            "layout" => "layout".into(),
            other => other.into(),
        };
        let s = s.trim().replace('\n', " ");
        if s.chars().count() > 90 {
            format!("{}…", s.chars().take(89).collect::<String>())
        } else {
            s
        }
    }

    fn validate(&self, i: usize) -> anyhow::Result<()> {
        let a = self.actions();
        if a.len() != 1 {
            bail!(
                "step {}: needs exactly one of run|spawn|wait|pane|task|agent|lease|layout, has {}",
                i + 1,
                if a.is_empty() {
                    "none".into()
                } else {
                    a.join(", ")
                }
            );
        }
        if a[0] == "pane" && self.expect.is_none() {
            bail!("step {}: `pane` needs `expect`", i + 1);
        }
        if self.save.is_some() && self.expect.is_none() {
            bail!(
                "step {}: `save` needs `expect` (with a capture group)",
                i + 1
            );
        }
        for r in self.expect.iter().chain(&self.not_expect) {
            regex_lite_check(r).with_context(|| format!("step {}", i + 1))?;
        }
        if let Some(o) = &self.only {
            if o != "fake" && o != "real" {
                bail!("step {}: only must be `fake` or `real`", i + 1);
            }
        }
        if let Some(ExitSpec::Word(w)) = &self.exit {
            if w != "any" && w != "nonzero" {
                bail!("step {}: exit must be a number, `any` or `nonzero`", i + 1);
            }
        }
        Ok(())
    }
}

/// A regex is checked with its `${NAME}` placeholders (filled in at run
/// time) replaced by a plain word.
fn regex_lite_check(r: &str) -> anyhow::Result<()> {
    let vars = regex::Regex::new(r"\$\{[A-Za-z_][A-Za-z0-9_]*\}").expect("static regex");
    let plain = vars.replace_all(r, "X");
    regex::Regex::new(&plain).with_context(|| format!("bad regex {r:?}"))?;
    Ok(())
}

impl Scenario {
    pub fn load(path: &Path) -> anyhow::Result<Scenario> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        let mut s: Scenario =
            serde_yaml::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
        if s.name.is_empty() {
            s.name = path
                .file_stem()
                .map(|x| x.to_string_lossy().into_owned())
                .unwrap_or_default();
        }
        s.path = path.to_path_buf();
        for g in &s.covers {
            jg_core::glob::validate(g)
                .map_err(|e| anyhow::anyhow!("{}: covers: {e}", path.display()))?;
        }
        for (i, st) in s.steps.iter().chain(&s.teardown).enumerate() {
            st.validate(i).with_context(|| path.display().to_string())?;
        }
        Ok(s)
    }

    pub fn timeout_secs(&self) -> u64 {
        self.timeout.unwrap_or(120)
    }
}

/// Every `*.yaml` in `dir`, sorted by file name.
pub fn load_dir(dir: &Path) -> anyhow::Result<Vec<Scenario>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("read scenario dir {}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "yaml" || x == "yml"))
        .collect();
    files.sort();
    files.iter().map(|f| Scenario::load(f)).collect()
}

/// Pick scenarios by name (or file stem, or a unique prefix). A path such
/// as `e2e/09-compact.yaml` (tab completion) picks by its file stem.
pub fn select(all: Vec<Scenario>, wanted: &[String]) -> anyhow::Result<Vec<Scenario>> {
    if wanted.is_empty() {
        return Ok(all);
    }
    let mut out = Vec::new();
    for w in wanted {
        let path = std::path::Path::new(w);
        let is_path =
            w.contains('/') || path.extension().is_some_and(|e| e == "yaml" || e == "yml");
        let stem = path.file_stem().map(|x| x.to_string_lossy().into_owned());
        let w = match stem {
            Some(stem) if is_path => stem,
            _ => w.clone(),
        };
        let w = &w;
        let hits: Vec<&Scenario> = all
            .iter()
            .filter(|s| s.name == *w || s.path.file_stem().is_some_and(|x| x == w.as_str()))
            .collect();
        let hits = if hits.is_empty() {
            all.iter()
                .filter(|s| {
                    s.name.starts_with(w.as_str())
                        || s.path
                            .file_stem()
                            .is_some_and(|x| x.to_string_lossy().starts_with(w.as_str()))
                })
                .collect()
        } else {
            hits
        };
        match hits.as_slice() {
            [one] => out.push((*one).clone()),
            [] => bail!(
                "no scenario {w:?} (have: {})",
                all.iter()
                    .map(|s| s.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            many => bail!(
                "scenario {w:?} is ambiguous: {}",
                many.iter()
                    .map(|s| s.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_needs_exactly_one_action() {
        let s: Step = serde_yaml::from_str("run: 'true'\nwait: 'true'").unwrap();
        assert!(s.validate(0).is_err());
        let s: Step = serde_yaml::from_str("expect: x").unwrap();
        assert!(s.validate(0).is_err());
        let s: Step = serde_yaml::from_str("task: {id: t1, status: done}").unwrap();
        s.validate(0).unwrap();
        assert_eq!(s.action(), "task");
        let s: Step = serde_yaml::from_str("pane: {agent: lead}").unwrap();
        assert!(s.validate(0).is_err(), "pane needs expect");
        let s: Step = serde_yaml::from_str("run: x\nexit: maybe").unwrap();
        assert!(s.validate(0).is_err());
    }

    #[test]
    fn only_picks_fake_or_real_runs() {
        let step = |y: &str| serde_yaml::from_str::<Step>(y).unwrap();
        let always = step("run: x");
        assert!(always.runs(false) && always.runs(true));
        let fake = step("run: x\nonly: fake");
        fake.validate(0).unwrap();
        assert!(fake.runs(false) && !fake.runs(true));
        let real = step("run: x\nonly: real");
        assert!(!real.runs(false) && real.runs(true));
        assert!(step("run: x\nonly: sometimes").validate(0).is_err());
    }

    #[test]
    fn unknown_fields_are_refused() {
        assert!(serde_yaml::from_str::<Step>("run: x\nexpct: y").is_err());
    }

    #[test]
    fn select_by_name_stem_or_prefix() {
        let mk = |n: &str, f: &str| Scenario {
            name: n.into(),
            description: String::new(),
            real_ok: false,
            known_fail: None,
            timeout: None,
            covers: vec![],
            requires: vec![],
            env: Default::default(),
            files: Default::default(),
            steps: vec![],
            teardown: vec![],
            path: PathBuf::from(format!("e2e/{f}.yaml")),
        };
        let all = vec![
            mk("worker-flow", "01-worker-flow"),
            mk("lease-guard", "02-lease-guard"),
        ];
        let names = |v: Vec<Scenario>| v.into_iter().map(|s| s.name).collect::<Vec<_>>();
        assert_eq!(names(select(all.clone(), &[]).unwrap()).len(), 2);
        assert_eq!(
            names(
                select(
                    all.clone(),
                    &[
                        "e2e/02-lease-guard.yaml".into(),
                        "01-worker-flow.yml".into()
                    ]
                )
                .unwrap()
            ),
            ["lease-guard", "worker-flow"]
        );
        assert_eq!(
            names(select(all.clone(), &["lease-guard".into()]).unwrap()),
            ["lease-guard"]
        );
        assert_eq!(
            names(select(all.clone(), &["01-worker-flow".into()]).unwrap()),
            ["worker-flow"]
        );
        assert_eq!(
            names(select(all.clone(), &["02".into()]).unwrap()),
            ["lease-guard"]
        );
        assert!(select(all.clone(), &["0".into()]).is_err());
        assert!(select(all, &["zzz".into()]).is_err());
    }
}
