//! `finish`'s second gate run, in an isolated tree, after a shared-tree
//! failure (see [`super::isolate`]).

use super::isolate::{dirty_outside, run_isolated, GateConfig};
use crate::{glob, tx_leases, SqliteLedger};
use jg_proto::{GateResult, IsolatedGate, Ledger, Result};
use serde_json::json;
use std::time::Duration;

/// Event kind recorded for every isolated re-run.
pub const EVENT: &str = "task.gate_isolated";

impl SqliteLedger {
    /// The shared run of `id`'s gate `cmd` failed with `shared`: run it again
    /// isolated when the `gate:` config allows it. Returns the result that
    /// decides the outcome: the isolated one when it ran (with
    /// [`GateResult::isolated`] set), else `shared` with the setup error.
    pub(crate) fn gate_rerun_isolated(
        &self,
        id: &str,
        agent: &str,
        cmd: &str,
        shared: GateResult,
        timeout: Duration,
    ) -> Result<GateResult> {
        let cfg = GateConfig::load(&self.root);
        if shared.passed || !cfg.isolate_on_fail || !super::is_work_tree(&self.root) {
            return Ok(shared);
        }
        let own_globs: Vec<String> = self
            .read(|tx| tx_leases(tx, "WHERE task_id = ?1", &[&id]))?
            .into_iter()
            .map(|l| l.glob)
            .collect();
        let foreign: Vec<(String, String)> = self
            .read(|tx| tx_leases(tx, "WHERE task_id != ?1", &[&id]))?
            .into_iter()
            .map(|l| (l.glob, l.task_id))
            .collect();
        let changed = super::changed_paths(&self.root);
        let mut own: Vec<String> = self.touched(id)?.into_iter().map(|t| t.path).collect();
        for p in &changed {
            if !own.contains(p) && own_globs.iter().any(|g| glob::matches(g, p)) {
                own.push(p.clone());
            }
        }
        // A touched file another task leases now is that task's change.
        own.retain(|p| !foreign.iter().any(|(g, _)| glob::matches(g, p)));
        let (dirty, holders) = dirty_outside(&changed, &own, &foreign);
        let mut info = IsolatedGate {
            passed: false,
            shared_output: shared.output.clone(),
            dirty,
            holders,
            error: None,
        };
        let out = match run_isolated(&self.root, id, cmd, timeout, &own, &cfg) {
            Ok(r) => {
                info.passed = r.passed;
                GateResult {
                    isolated: Some(info.clone()),
                    ..r
                }
            }
            Err(e) => {
                info.error = Some(e.to_string());
                GateResult {
                    isolated: Some(info.clone()),
                    ..shared
                }
            }
        };
        let cause = match (&info.error, info.passed) {
            (Some(_), _) => "unknown: the isolated run could not be set up",
            (None, true) => "other work in the tree",
            (None, false) => "the task's own change",
        };
        let _ = self.emit(
            EVENT,
            Some(id),
            Some(agent),
            json!({
                "passed": info.passed,
                "cause": cause,
                "dirty": info.dirty,
                "holders": info.holders,
                "error": info.error,
            }),
        );
        Ok(out)
    }

    /// The latest isolated re-run of `id`'s gate (the data of its
    /// `task.gate_isolated` event), or None when its gate never ran again.
    pub fn last_gate_rerun(&self, id: &str) -> Result<Option<serde_json::Value>> {
        self.read(|tx| {
            let v: Option<String> = tx
                .query_row(
                    "SELECT data FROM events WHERE task_id = ?1 AND kind = ?2 \
                     ORDER BY seq DESC LIMIT 1",
                    rusqlite::params![id, EVENT],
                    |r| r.get(0),
                )
                .ok();
            Ok(v.and_then(|s| serde_json::from_str(&s).ok()))
        })
    }
}

/// Which run decided a finished gate: `shared` or `isolated`.
pub fn decided_by(g: &GateResult) -> &'static str {
    match &g.isolated {
        Some(i) if i.error.is_none() => "isolated",
        _ => "shared",
    }
}

/// One line for an isolated re-run: what it found and which run decided.
pub fn isolated_line(i: &IsolatedGate) -> String {
    if let Some(e) = &i.error {
        return format!("shared (the isolated re-run could not be set up: {e})");
    }
    if !i.passed {
        return "isolated: failed there too, the failure is the task's own".into();
    }
    let dirty = if i.dirty.is_empty() {
        String::new()
    } else {
        format!(": {}", i.dirty.join(", "))
    };
    format!("isolated: passed, the shared failure came from other work in the tree{dirty}")
}

/// [`isolated_line`] for the data of a `task.gate_isolated` event
/// ([`SqliteLedger::last_gate_rerun`]).
pub fn rerun_line(v: &serde_json::Value) -> String {
    let list = |k: &str| -> Vec<String> {
        v[k].as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    isolated_line(&IsolatedGate {
        passed: v["passed"].as_bool().unwrap_or(false),
        shared_output: String::new(),
        dirty: list("dirty"),
        holders: list("holders"),
        error: v["error"].as_str().map(str::to_string),
    })
}
