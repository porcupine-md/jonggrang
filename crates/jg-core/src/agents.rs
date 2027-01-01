//! Agent lifecycle in the ledger: forgetting a gone agent (`agent forget`,
//! `agent prune`) and the id high-water mark that keeps a forgotten id from
//! being handed out again.
use crate::{tx_current, tx_emit, tx_get_agent, Ctx, SqliteLedger};
use jg_proto::*;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// `meta` key: the highest `a<N>` ever allocated to an agent that has since
/// been forgotten. `tx_new_agent_id` never goes at or below it, so old
/// tasks, events and messages that name a forgotten id never point at a
/// new agent.
pub const ID_HWM_META: &str = "agent_id_hwm";

/// Agent lifecycle schema: nothing beyond the core tables (the high-water
/// mark lives in `meta`).
pub(crate) fn migrate(_conn: &Connection) -> rusqlite::Result<()> {
    Ok(())
}

/// `meta` key prefix of an agent's model selection (`agent.model.<id>`).
pub const MODEL_META_PREFIX: &str = "agent.model.";

/// `meta` key: the team's permission mode, `ask` (`up --ask`) or `auto`
/// (full automation). Written by `up`, removed by `down`; every relaunch
/// (`agent restart`, `agent add`, fresh_after_task, the watchdog,
/// auto_restart_stale, `up` restarting a dead team) reads it, so a restart
/// never drops `--ask`.
pub const TEAM_PERMISSION_META: &str = "team.permission";

/// `meta` key prefix of the permission mode an agent was last launched
/// with (`agent.permission.<id>`: `ask` or `auto`).
pub const PERMISSION_META_PREFIX: &str = "agent.permission.";

/// A permission-mode value as stored in `meta`.
fn ask_value(ask: bool) -> &'static str {
    if ask {
        "ask"
    } else {
        "auto"
    }
}

/// The model, thinking effort and profile an agent was started with
/// (`up`, `agent add`). Restart reuses it; status and the board show it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentModel {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// An effort level (`off` … `max`), as text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The jonggrang.yaml profile it came from, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// A reviewer's focus: the review lane it works (None = `code`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<String>,
}

impl AgentModel {
    pub fn is_empty(&self) -> bool {
        self.model.is_none()
            && self.effort.is_none()
            && self.profile.is_none()
            && self.focus.is_none()
    }

    /// The review lane a reviewer with this selection works.
    pub fn focus(&self) -> &str {
        self.focus.as_deref().unwrap_or(jg_proto::DEFAULT_LANE)
    }

    /// `gpt-5.5@high`, `@high`, `gpt-5.5`; empty when neither is set.
    pub fn label(&self) -> String {
        match (&self.model, &self.effort) {
            (Some(m), Some(e)) => format!("{m}@{e}"),
            (Some(m), None) => m.clone(),
            (None, Some(e)) => format!("@{e}"),
            (None, None) => String::new(),
        }
    }
}

/// A profile name: letters, digits, `-`, `_` (at most 64).
pub fn valid_profile_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// `id`'s recorded model selection.
pub(crate) fn tx_agent_model(tx: &Transaction, id: &str) -> Result<Option<AgentModel>> {
    let v: Option<String> = tx
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            params![format!("{MODEL_META_PREFIX}{id}")],
            |r| r.get(0),
        )
        .optional()
        .ctx("agent model")?;
    Ok(v.and_then(|s| serde_json::from_str(&s).ok()))
}

/// The id high-water mark (0 when nothing was forgotten).
pub(crate) fn tx_id_hwm(tx: &Transaction) -> Result<u64> {
    let v: Option<String> = tx
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            params![ID_HWM_META],
            |r| r.get(0),
        )
        .optional()
        .ctx("id hwm")?;
    Ok(v.and_then(|s| s.parse().ok()).unwrap_or(0))
}

impl SqliteLedger {
    /// Record the model selection `id` runs with (an empty one clears it).
    pub fn set_agent_model(&self, id: &str, m: &AgentModel) -> Result<()> {
        let key = format!("{MODEL_META_PREFIX}{id}");
        if m.is_empty() {
            self.take_meta(&key).map(|_| ())
        } else {
            self.set_meta(&key, &crate::to_json(m))
        }
    }

    /// `id`'s recorded model selection (default when none).
    pub fn agent_model(&self, id: &str) -> Result<AgentModel> {
        Ok(self
            .get_meta(&format!("{MODEL_META_PREFIX}{id}"))?
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default())
    }

    /// Record the team's permission mode (`up`): `ask` true for `up --ask`.
    pub fn set_team_ask(&self, ask: bool) -> Result<()> {
        self.set_meta(TEAM_PERMISSION_META, ask_value(ask))
    }

    /// Forget the team's permission mode (`down`: the next `up` decides).
    pub fn clear_team_ask(&self) -> Result<()> {
        self.take_meta(TEAM_PERMISSION_META).map(|_| ())
    }

    /// The team runs with `--ask` (recorded by `up`; nothing recorded:
    /// full automation, the default).
    pub fn team_ask(&self) -> Result<bool> {
        Ok(self.get_meta(TEAM_PERMISSION_META)?.as_deref() == Some("ask"))
    }

    /// Record the permission mode agent `id` was launched with.
    pub fn set_agent_ask(&self, id: &str, ask: bool) -> Result<()> {
        self.set_meta(&format!("{PERMISSION_META_PREFIX}{id}"), ask_value(ask))
    }

    /// Agent `id` was last launched with `--ask`.
    pub fn agent_ask(&self, id: &str) -> Result<bool> {
        Ok(self
            .get_meta(&format!("{PERMISSION_META_PREFIX}{id}"))?
            .as_deref()
            == Some("ask"))
    }

    /// Must a (re)launch of agent `id` (`None`: a new agent) ask? Yes when
    /// the team runs with `--ask` or the agent was last launched with it:
    /// a restart keeps the stricter mode and never escalates to automation.
    ///
    /// A team an older jonggrang started recorded neither: then a live
    /// permission mode its hooks reported that is not `bypassPermissions`
    /// (this agent's, or for a new agent any live unrecorded agent's)
    /// means ask.
    pub fn launch_ask(&self, id: Option<&str>) -> Result<bool> {
        let team = self.get_meta(TEAM_PERMISSION_META)?;
        if team.as_deref() == Some("ask") {
            return Ok(true);
        }
        let asks = |m: &Option<String>| m.as_deref().is_some_and(|m| m != "bypassPermissions");
        if let Some(id) = id {
            match self
                .get_meta(&format!("{PERMISSION_META_PREFIX}{id}"))?
                .as_deref()
            {
                Some(v) => return Ok(v == "ask"),
                None if asks(&self.agent_runtime(id)?.permission_mode) => return Ok(true),
                None => {}
            }
        }
        if team.is_some() {
            return Ok(false);
        }
        // Only agents with no recorded mode (an older jonggrang's).
        let recorded = self.meta_keys(PERMISSION_META_PREFIX)?;
        let live: Vec<String> = self
            .list_agents()?
            .into_iter()
            .filter(|a| a.status != "gone")
            .map(|a| a.id)
            .filter(|a| !recorded.contains(&format!("{PERMISSION_META_PREFIX}{a}")))
            .collect();
        Ok(self
            .agent_runtimes()?
            .iter()
            .any(|(a, rt)| live.contains(a) && asks(&rt.permission_mode)))
    }

    /// Remove a gone agent with no current task: its row (so its name and
    /// aliases are free again) and its home-tab and hidden marks. Its id is
    /// never reused. Emits `agent.forgotten`.
    pub fn forget_agent(&self, who: &str) -> Result<AgentInfo> {
        self.write(|tx| {
            let a = tx_get_agent(tx, who)?;
            if a.status != "gone" {
                return Err(Error::Conflict(format!(
                    "{} is {}, not gone: stop it first (`jonggrang agent stop {}`)",
                    a.name, a.status, a.name
                )));
            }
            if let Some(t) = tx_current(tx, &a.id)? {
                return Err(Error::Conflict(format!(
                    "{} still holds task {} ({}): finish, block or retry it first",
                    a.name,
                    t.id,
                    t.status.as_str()
                )));
            }
            if is_agent_id_shaped(&a.id) {
                if let Ok(n) = a.id[1..].parse::<u64>() {
                    if n > tx_id_hwm(tx)? {
                        tx.execute(
                            "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
                            params![ID_HWM_META, n.to_string()],
                        )
                        .ctx("id hwm")?;
                    }
                }
            }
            tx.execute("DELETE FROM agents WHERE id = ?1", params![a.id])
                .ctx("forget agent")?;
            for prefix in [
                Self::HOME_TAB_META_PREFIX,
                Self::HIDDEN_META_PREFIX,
                MODEL_META_PREFIX,
                PERMISSION_META_PREFIX,
            ] {
                tx.execute(
                    "DELETE FROM meta WHERE key = ?1",
                    params![format!("{prefix}{}", a.id)],
                )
                .ctx("forget agent")?;
            }
            tx_emit(
                tx,
                "agent.forgotten",
                None,
                Some(&a.id),
                &json!({"name": a.name, "aliases": a.aliases}),
            )?;
            Ok(a)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(name: &str, status: &str) -> AgentInfo {
        AgentInfo {
            id: String::new(),
            name: name.into(),
            aliases: vec![],
            role: Role::Worker,
            kind: "claude".into(),
            pane_id: None,
            status: status.into(),
            context_used: None,
            last_seen: 0,
        }
    }

    #[test]
    fn forget_frees_the_name_and_never_reuses_the_id() {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        l.register_agent(agent("lead", "idle")).unwrap();
        l.register_agent(agent("worker-1", "gone")).unwrap();
        l.rename_agent("worker-1", "w-old").unwrap();
        let a = l.get_agent("w-old").unwrap();
        assert_eq!(a.id, "a2");
        l.set_home_tab("a2", "team").unwrap();
        l.hide_agent("a2", "team").unwrap();

        let f = l.forget_agent("worker-1").unwrap();
        assert_eq!(f.id, "a2");
        assert!(l.get_agent("a2").is_err());
        assert!(l.resolve_agent("worker-1").unwrap().is_none());
        assert!(l.home_tab("a2").unwrap().is_none());
        assert!(l.hidden_origin("a2").unwrap().is_none());
        let ev = l.events_since(0).unwrap();
        assert!(ev
            .iter()
            .any(|e| e.kind == "agent.forgotten" && e.agent.as_deref() == Some("a2")));

        // The name and the alias are free; the id is not.
        l.register_agent(agent("worker-1", "starting")).unwrap();
        assert_eq!(l.get_agent("worker-1").unwrap().id, "a3");
        l.register_agent(agent("w-old", "starting")).unwrap();
        assert_eq!(l.get_agent("w-old").unwrap().id, "a4");
    }

    #[test]
    fn agent_model_is_kept_and_forgotten_with_the_agent() {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        l.register_agent(agent("worker-1", "gone")).unwrap();
        assert!(l.agent_model("a1").unwrap().is_empty());
        let m = AgentModel {
            model: Some("openai/gpt-5.5".into()),
            effort: Some("high".into()),
            profile: Some("deep".into()),
            focus: None,
        };
        l.set_agent_model("a1", &m).unwrap();
        assert_eq!(l.agent_model("a1").unwrap(), m);
        assert_eq!(m.label(), "openai/gpt-5.5@high");
        // The hook reads it through the Ledger trait to size the context budget.
        assert_eq!(
            jg_proto::Ledger::agent_model_id(&l, "a1")
                .unwrap()
                .as_deref(),
            Some("openai/gpt-5.5")
        );
        l.forget_agent("a1").unwrap();
        assert_eq!(jg_proto::Ledger::agent_model_id(&l, "a1").unwrap(), None);
        assert!(l.agent_model("a1").unwrap().is_empty());
        // An empty selection clears it.
        l.set_agent_model("a9", &m).unwrap();
        l.set_agent_model("a9", &AgentModel::default()).unwrap();
        assert!(l
            .get_meta(&format!("{MODEL_META_PREFIX}a9"))
            .unwrap()
            .is_none());
    }

    #[test]
    fn agent_ask_mode_is_kept_for_relaunch_and_forgotten_with_the_agent() {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        l.register_agent(agent("worker-1", "gone")).unwrap();
        // Nothing recorded: full automation.
        assert!(!l.team_ask().unwrap());
        assert!(!l.launch_ask(Some("a1")).unwrap());
        assert!(!l.launch_ask(None).unwrap());
        // `up --ask`: every launch asks, new agents too.
        l.set_team_ask(true).unwrap();
        assert!(l.launch_ask(None).unwrap());
        assert!(l.launch_ask(Some("a1")).unwrap());
        // An agent launched with --ask keeps asking even if the team's
        // record is gone (never escalate on restart).
        l.set_agent_ask("a1", true).unwrap();
        l.clear_team_ask().unwrap();
        assert!(!l.team_ask().unwrap());
        assert!(l.launch_ask(Some("a1")).unwrap());
        assert!(!l.launch_ask(None).unwrap());
        l.set_agent_ask("a1", false).unwrap();
        assert!(!l.launch_ask(Some("a1")).unwrap());
        // An automated team: explicit `auto`.
        l.set_team_ask(false).unwrap();
        assert!(!l.launch_ask(None).unwrap());
        l.set_agent_ask("a1", true).unwrap();
        l.forget_agent("a1").unwrap();
        assert!(!l.agent_ask("a1").unwrap());
    }

    /// A team an older jonggrang started with --ask recorded no mode: the
    /// mode its agents' hooks reported decides, so a restart onto the new
    /// binary (auto_restart_stale) does not come up in bypass.
    #[test]
    fn agent_ask_mode_falls_back_to_the_reported_permission_mode() {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        l.register_agent(agent("worker-1", "idle")).unwrap();
        l.register_agent(agent("worker-2", "idle")).unwrap();
        assert!(!l.launch_ask(Some("a1")).unwrap());
        l.record_agent_runtime("a1", None, Some("default")).unwrap();
        l.record_agent_runtime("a2", None, Some("bypassPermissions"))
            .unwrap();
        assert!(l.launch_ask(Some("a1")).unwrap());
        // A teammate in bypass beside an asking one is the escalated
        // session this guards against: it asks too, as does a new agent.
        assert!(l.launch_ask(Some("a2")).unwrap());
        assert!(l.launch_ask(None).unwrap());
        // A recorded mode wins over the reported one.
        l.set_agent_ask("a1", false).unwrap();
        assert!(!l.launch_ask(Some("a1")).unwrap());
        l.set_team_ask(false).unwrap();
        assert!(!l.launch_ask(None).unwrap());
        // An automated team (all bypass, nothing recorded) stays automated.
        l.clear_team_ask().unwrap();
        l.set_agent_ask("a1", false).unwrap();
        l.record_agent_runtime("a1", None, Some("bypassPermissions"))
            .unwrap();
        assert!(!l.launch_ask(Some("a2")).unwrap());
        assert!(!l.launch_ask(None).unwrap());
    }

    /// A ledger from before task profiles gets the column on open.
    #[test]
    fn an_old_tasks_table_gains_the_profile_column() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join(".jonggrang")).unwrap();
        let c = Connection::open(crate::db_path(d.path())).unwrap();
        c.execute_batch(
            "CREATE TABLE tasks (id TEXT PRIMARY KEY, title TEXT NOT NULL, goal TEXT NOT NULL DEFAULT '', \
             role TEXT NOT NULL, paths TEXT NOT NULL DEFAULT '[]', deps TEXT NOT NULL DEFAULT '[]', \
             agent TEXT, graph TEXT, accept TEXT, preview TEXT, status TEXT NOT NULL, assignee TEXT, \
             note TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
             INSERT INTO tasks VALUES ('t1','old','','worker','[]','[]',NULL,NULL,NULL,NULL,'queued',NULL,NULL,0,0);",
        )
        .unwrap();
        drop(c);
        let l = SqliteLedger::open(d.path()).unwrap();
        assert_eq!(l.get_task("t1").unwrap().profile, None);
    }

    /// A task with a profile is claimed only by an agent of that profile;
    /// a task without one by anyone.
    #[test]
    fn a_tasks_profile_routes_the_claim() {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        l.register_agent(agent("plain", "idle")).unwrap();
        l.register_agent(agent("deep-1", "idle")).unwrap();
        l.set_agent_model(
            "a2",
            &AgentModel {
                profile: Some("deep".into()),
                ..AgentModel::default()
            },
        )
        .unwrap();
        let t = l
            .add_task(
                serde_json::from_value(json!({"title": "x", "paths": ["a/**"], "profile": "deep"}))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(t.profile.as_deref(), Some("deep"));
        assert!(l.next_task("a1").unwrap().is_none());
        assert_eq!(l.next_task("a2").unwrap().unwrap().id, t.id);
        l.add_task(serde_json::from_value(json!({"title": "y", "paths": ["b/**"]})).unwrap())
            .unwrap();
        assert!(l.next_task("a1").unwrap().is_some());
        let bad =
            l.add_task(serde_json::from_value(json!({"title": "z", "profile": "no way"})).unwrap());
        assert!(bad.unwrap_err().to_string().contains("profile"));
    }

    #[test]
    fn forget_refuses_live_agents_and_task_holders() {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        l.register_agent(agent("worker-1", "idle")).unwrap();
        let e = l.forget_agent("worker-1").unwrap_err().to_string();
        assert!(e.contains("not gone"), "{e}");
        assert!(l.forget_agent("nobody").is_err());

        l.add_task(serde_json::from_value(json!({"title": "x", "paths": ["src/**"]})).unwrap())
            .unwrap();
        l.next_task("a1").unwrap().unwrap();
        l.register_agent(AgentInfo {
            id: "a1".into(),
            ..agent("worker-1", "gone")
        })
        .unwrap();
        let e = l.forget_agent("worker-1").unwrap_err().to_string();
        assert!(e.contains("still holds task t1"), "{e}");
        assert!(l.get_agent("a1").is_ok());
    }
}
