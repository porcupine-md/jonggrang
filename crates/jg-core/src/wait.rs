//! The wait graph (`task_wait`): what a waiting task waits for, when it may
//! wake up, and cycles (deadlocks). Pure functions over tasks, leases and
//! waits, shared by the ledger (refusing a wait that closes a cycle) and the
//! orchestrator round (auto-wake, deadlock flag).
use crate::glob;
use jg_proto::*;
use std::collections::{HashMap, HashSet};

/// Tasks `w` waits for right now: its `on_task`, plus every other task
/// holding a lease that overlaps its `on_path`.
pub fn targets(w: &Wait, leases: &[Lease]) -> Vec<TaskId> {
    let mut out: Vec<TaskId> = Vec::new();
    if let Some(t) = &w.on_task {
        out.push(t.clone());
    }
    if let Some(p) = &w.on_path {
        for l in path_holders(&w.task_id, p, leases) {
            if !out.contains(&l) {
                out.push(l);
            }
        }
    }
    out
}

/// Tasks other than `me` whose lease overlaps `path` (a path or a glob).
pub fn path_holders(me: &str, path: &str, leases: &[Lease]) -> Vec<TaskId> {
    let mut out: Vec<TaskId> = Vec::new();
    for l in leases {
        if l.task_id != me && glob::overlap(path, &l.glob) && !out.contains(&l.task_id) {
            out.push(l.task_id.clone());
        }
    }
    out
}

/// A cycle in the wait graph as task ids, first == last (`t3 t4 t3`).
/// Only waiting tasks have outgoing edges. Deterministic: tasks are tried
/// in the order of `waits`.
pub fn find_cycle(waits: &[Wait], leases: &[Lease]) -> Option<Vec<TaskId>> {
    let edges: HashMap<&str, Vec<TaskId>> = waits
        .iter()
        .map(|w| (w.task_id.as_str(), targets(w, leases)))
        .collect();
    fn dfs(
        n: &str,
        edges: &HashMap<&str, Vec<TaskId>>,
        done: &mut HashSet<String>,
        stack: &mut Vec<String>,
    ) -> Option<Vec<TaskId>> {
        if let Some(k) = stack.iter().position(|s| s == n) {
            let mut c = stack[k..].to_vec();
            c.push(n.to_string());
            return Some(c);
        }
        if done.contains(n) {
            return None;
        }
        stack.push(n.to_string());
        for m in edges.get(n).map(Vec::as_slice).unwrap_or(&[]) {
            if let Some(c) = dfs(m, edges, done, stack) {
                return Some(c);
            }
        }
        stack.pop();
        done.insert(n.to_string());
        None
    }
    let mut done = HashSet::new();
    for w in waits {
        if let Some(c) = dfs(&w.task_id, &edges, &mut done, &mut Vec::new()) {
            return Some(c);
        }
    }
    None
}

/// `t3 → t4 → t3`
pub fn cycle_text(c: &[TaskId]) -> String {
    c.join(" → ")
}

/// Why a waiting task may continue.
#[derive(Debug, Clone, PartialEq)]
pub enum Wake {
    /// `on_task` is done (its commit, if any). With a path wait too, the path
    /// is free as well.
    Done {
        task: TaskId,
        commit: Option<String>,
    },
    /// Only a path wait, and no other task leases the path any more.
    PathFree { path: String },
    /// `on_task` stopped without finishing: blocked or review (note tail).
    Stopped {
        task: TaskId,
        status: TaskStatus,
        note: Option<String>,
    },
    /// `on_task` went back to the queue (its worker was gone) or was removed.
    Reclaimed { task: TaskId },
}

/// Should the waiting task of `w` wake up now? Every condition given must be
/// met (`on_task` done, `on_path` free); bad news about `on_task` (blocked, cancelled,
/// review, reclaimed) wakes it at once so its agent can decide.
pub fn wake_reason(w: &Wait, tasks: &[Task], leases: &[Lease]) -> Option<Wake> {
    let mut task_done: Option<Wake> = None;
    if let Some(on) = &w.on_task {
        match tasks.iter().find(|t| &t.id == on) {
            None => return Some(Wake::Reclaimed { task: on.clone() }),
            Some(t) => match t.status {
                TaskStatus::Done => {
                    task_done = Some(Wake::Done {
                        task: on.clone(),
                        commit: t.note.clone().filter(|n| !n.trim().is_empty()),
                    })
                }
                TaskStatus::Blocked | TaskStatus::Review | TaskStatus::Cancelled => {
                    return Some(Wake::Stopped {
                        task: on.clone(),
                        status: t.status,
                        note: t.note.clone(),
                    })
                }
                TaskStatus::Queued if w.on_status.is_some_and(|s| s.is_active()) => {
                    return Some(Wake::Reclaimed { task: on.clone() })
                }
                _ => return None,
            },
        }
    }
    if let Some(p) = &w.on_path {
        if !path_holders(&w.task_id, p, leases).is_empty() {
            return None;
        }
        if task_done.is_none() {
            return Some(Wake::PathFree { path: p.clone() });
        }
    }
    task_done
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(id: &str, on: Option<&str>, path: Option<&str>) -> Wait {
        Wait {
            task_id: id.into(),
            agent: format!("a-{id}"),
            on_task: on.map(str::to_string),
            on_path: path.map(str::to_string),
            reason: String::new(),
            since: 0,
            on_status: Some(TaskStatus::Running),
        }
    }

    fn lease(task: &str, g: &str) -> Lease {
        Lease {
            glob: g.into(),
            task_id: task.into(),
            holder: format!("a-{task}"),
            acquired_at: 0,
        }
    }

    #[test]
    fn cycles_through_tasks_and_paths() {
        let leases = vec![lease("t4", "src/b/**"), lease("t3", "src/a/**")];
        assert_eq!(find_cycle(&[wait("t3", Some("t4"), None)], &leases), None);
        let c = find_cycle(
            &[wait("t3", Some("t4"), None), wait("t4", Some("t3"), None)],
            &leases,
        );
        assert_eq!(c.unwrap(), vec!["t3", "t4", "t3"]);
        // t3 waits on a path t4 holds; t4 waits on t3.
        let c = find_cycle(
            &[
                wait("t3", None, Some("src/b/x.rs")),
                wait("t4", Some("t3"), None),
            ],
            &leases,
        );
        assert_eq!(cycle_text(&c.unwrap()), "t3 → t4 → t3");
        // A path wait never points at the waiter's own lease.
        assert_eq!(
            find_cycle(&[wait("t3", None, Some("src/a/x.rs"))], &leases),
            None
        );
    }

    #[test]
    fn wake_conditions() {
        let mk = |id: &str, st: TaskStatus, note: Option<&str>| Task {
            id: id.into(),
            title: id.into(),
            goal: String::new(),
            role: Role::Worker,
            paths: vec![],
            deps: vec![],
            agent: None,
            profile: None,
            graph: None,
            accept: None,
            preview: None,
            reviews: None,
            status: st,
            assignee: None,
            note: note.map(str::to_string),
            created_at: 0,
            updated_at: 0,
        };
        let leases = vec![lease("t2", "src/b/**")];
        let w = wait("t3", Some("t2"), None);
        let tasks = vec![mk("t2", TaskStatus::Running, None)];
        assert_eq!(wake_reason(&w, &tasks, &leases), None);
        let tasks = vec![mk("t2", TaskStatus::Done, Some("abc123"))];
        assert_eq!(
            wake_reason(&w, &tasks, &leases),
            Some(Wake::Done {
                task: "t2".into(),
                commit: Some("abc123".into())
            })
        );
        let tasks = vec![mk("t2", TaskStatus::Blocked, Some("need help"))];
        assert!(matches!(
            wake_reason(&w, &tasks, &leases),
            Some(Wake::Stopped {
                status: TaskStatus::Blocked,
                ..
            })
        ));
        // Queued: reclaimed if it was active when the wait began, else not
        // started yet.
        let tasks = vec![mk("t2", TaskStatus::Queued, None)];
        assert!(matches!(
            wake_reason(&w, &tasks, &leases),
            Some(Wake::Reclaimed { .. })
        ));
        let mut w2 = w.clone();
        w2.on_status = Some(TaskStatus::Queued);
        assert_eq!(wake_reason(&w2, &tasks, &leases), None);
        // Path: free once nobody else leases it.
        let wp = wait("t3", None, Some("src/b/x.rs"));
        assert_eq!(wake_reason(&wp, &[], &leases), None);
        assert_eq!(
            wake_reason(&wp, &[], &[]),
            Some(Wake::PathFree {
                path: "src/b/x.rs".into()
            })
        );
        // Both: the task done and the path free.
        let wb = wait("t3", Some("t2"), Some("src/b/x.rs"));
        let tasks = vec![mk("t2", TaskStatus::Done, None)];
        assert_eq!(wake_reason(&wb, &tasks, &leases), None);
        assert!(matches!(
            wake_reason(&wb, &tasks, &[]),
            Some(Wake::Done { .. })
        ));
    }
}
