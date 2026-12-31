//! The control socket's peer ops (`jonggrang peer …`):
//!
//! - `{"op":"peers"}` → `{"peers":[{"id","online":"iroh"|"lite"|null,"queued":N}]}`
//! - `{"op":"peer_board","peer":ID,"project":P|"","wait":secs}` →
//!   `{"board":{…}}` (cut to the scope the peer gives us) or
//!   `{"unavailable":why}` (offline, older peer, out of scope, no answer).
//! - `{"op":"peer_invite","mode":M,"projects":[P…],"expires":secs|null,"ttl":secs,"lite":bool,"as":N|null}`
//!   → `{"code","ticket","ttl","host_id","name"[,"lite":[ADDR…]]}`, then for
//!   the request that gives the code `{"request":{"device","name","mode",
//!   "expires","projects","peer":true}}`, answered with
//!   `{"approve":bool,"reason":R}`; then `{"paired":Peer}` once the other
//!   side granted and both rows are saved, or `{"closed":why}`.
//! - `{"op":"peer_add","ticket":T | "lite":[ADDR…],"host":ID,"code":C,
//!   "name_here":N|"","name_there":N,"transport":"iroh"|"lite"|null}` (an
//!   empty `name_here`: the name the other server asks for) →
//!   `{"offered":{"host","name","mode","expires"}}` (what the other server
//!   lets us do), answered with `{"granted":M,"projects":[P…]}` or
//!   `{"deny":why}`; then `{"paired":Peer}` or `{"error":…}`.

use std::net::SocketAddr;
use std::str::FromStr;
use std::time::{Duration, Instant};

use anyhow::Result;
use iroh::EndpointId;
use serde_json::{json, Value};
use tokio::io::{AsyncBufRead, AsyncBufReadExt};
use tokio::net::unix::OwnedWriteHalf;
use tokio::sync::oneshot;

use super::send;
use crate::daemon::{Answer, Daemon, Decision, Offered, PeerJoin};
use crate::peer::{peers_path, valid_project, PeerMode};
use crate::store::{now, read_log};
use crate::Ticket;

/// How long `peer_invite` waits, after the host approved, for the other
/// side's user to grant (the daemon's own limit is 15 minutes).
const GRANT_WAIT: Duration = Duration::from_secs(15 * 60 + 5);

fn strs(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn projects_of(v: &Value) -> Result<Vec<String>, String> {
    let ps = strs(v);
    match ps.iter().find(|p| !valid_project(p)) {
        Some(p) => Err(format!("bad project name {p:?}")),
        None => Ok(ps),
    }
}

/// `peers`: each peer's live transport and queued envelopes.
pub(super) async fn list(d: &Daemon, w: &mut OwnedWriteHalf) -> Result<()> {
    let _ = d.reload_peers();
    let rows: Vec<Value> = d
        .peer_store()
        .peers
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "online": d.peer_online(&p.id),
                "queued": d.inner.cfg.peer_io.outbox.unacked(&p.id).len(),
            })
        })
        .collect();
    send(w, &json!({ "peers": rows })).await
}

/// `peer_board`: one peer's board over its live link.
pub(super) async fn board(d: &Daemon, req: &Value, w: &mut OwnedWriteHalf) -> Result<()> {
    let peer = req["peer"].as_str().unwrap_or_default();
    let project = req["project"].as_str().unwrap_or_default();
    let wait = Duration::from_secs(
        req["wait"]
            .as_u64()
            .unwrap_or(crate::peer::BOARD_TIMEOUT.as_secs())
            .clamp(1, 60),
    );
    if !project.is_empty() && !valid_project(project) {
        return send(
            w,
            &json!({"error": format!("bad project name {project:?}")}),
        )
        .await;
    }
    if d.peer_store().get(peer).is_none() {
        return send(w, &json!({"error": format!("no peer {peer}")})).await;
    }
    match d.peer_board(peer, project, wait).await {
        Ok(b) => send(w, &json!({ "board": b })).await,
        Err(e) => send(w, &json!({ "unavailable": e })).await,
    }
}

pub(super) async fn invite<R: AsyncBufRead + Unpin>(
    d: &Daemon,
    req: &Value,
    r: &mut R,
    w: &mut OwnedWriteHalf,
) -> Result<()> {
    let mode: PeerMode = match req["mode"].as_str().unwrap_or("read-only").parse() {
        Ok(m) => m,
        Err(e) => return send(w, &json!({"error": e.to_string()})).await,
    };
    let projects = match projects_of(&req["projects"]) {
        Ok(p) => p,
        Err(e) => return send(w, &json!({ "error": e })).await,
    };
    let expires = req["expires"].as_u64();
    let known_as = match req["as"].as_str() {
        Some(n) => match crate::peer::clean_peer_name(n) {
            Ok(n) => Some(n),
            Err(e) => return send(w, &json!({"error": e.to_string()})).await,
        },
        None => None,
    };
    let lite = req["lite"].as_bool() == Some(true);
    let lite_addrs = d.lite_dial_addrs();
    if lite && lite_addrs.is_empty() {
        return send(
            w,
            &json!({"error": "the tunnel daemon runs without the lite transport; restart it with `jonggrang tunnel up --lite`"}),
        )
        .await;
    }
    let ttl = Duration::from_secs(req["ttl"].as_u64().unwrap_or(600));
    let name = known_as
        .clone()
        .unwrap_or_else(|| d.inner.cfg.peer_name.clone());
    let mut offer = d.offer_peer_pair_as(mode, projects, expires, ttl, known_as);
    let mut first = json!({
        "code": offer.code,
        "ticket": offer.ticket.encode(),
        "ttl": ttl.as_secs(),
        "host_id": d.id().to_string(),
        "name": name,
    });
    if lite {
        first["lite"] = json!(lite_addrs.iter().map(|a| a.to_string()).collect::<Vec<_>>());
    }
    send(w, &first).await?;
    let id = offer.id;
    let result = async {
        let mut line = String::new();
        let approval = tokio::select! {
            a = offer.requests.recv() => a,
            _ = tokio::time::sleep(ttl) => {
                return send(w, &json!({"closed": "the pairing code expired"})).await;
            }
            // The client went away (or spoke out of turn): cancel.
            _ = r.read_line(&mut line) => return Ok(()),
        };
        let Some(approval) = approval else {
            return send(
                w,
                &json!({"closed": "pairing closed after too many wrong codes"}),
            )
            .await;
        };
        let device = approval.device.clone();
        send(
            w,
            &json!({"request": {
                "device": approval.device,
                "name": approval.name,
                "mode": mode,
                "expires": approval.expires,
                "projects": approval.projects,
                "peer": true,
            }}),
        )
        .await?;
        line.clear();
        let approve = match r.read_line(&mut line).await {
            Ok(n) if n > 0 => {
                let v: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
                if v["approve"].as_bool() == Some(true) {
                    Answer::Approve
                } else {
                    Answer::Deny(v["reason"].as_str().unwrap_or("denied by the host").into())
                }
            }
            _ => Answer::Deny("nobody on the host to approve the pairing".into()),
        };
        let approved = matches!(approve, Answer::Approve);
        let logged = read_log(&d.inner.cfg.dir.log(), None).map_or(0, |l| l.len());
        approval.answer(approve);
        if !approved {
            return Ok(());
        }
        // The other side's user now says what we may do there; the row
        // appears in peers.json once both sides saved it.
        let start = Instant::now();
        let since = now();
        loop {
            if let Some(p) = crate::peer::PeerStore::load(&peers_path(&d.inner.cfg.dir))
                .ok()
                .and_then(|s| s.get(&device).cloned())
                .filter(|p| p.added >= since.saturating_sub(5))
            {
                return send(w, &json!({ "paired": p })).await;
            }
            let refused = read_log(&d.inner.cfg.dir.log(), None)
                .ok()
                .and_then(|l| {
                    l.into_iter().skip(logged).find(|e| {
                        e.event == "refuse"
                            && e.kind.as_deref() == Some("peer")
                            && e.device.as_deref() == Some(device.as_str())
                    })
                })
                .and_then(|e| e.reason);
            if let Some(why) = refused {
                return send(w, &json!({ "closed": why })).await;
            }
            if start.elapsed() > GRANT_WAIT {
                return send(w, &json!({"closed": "no answer from the other side"})).await;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    .await;
    d.cancel_offer(id);
    result
}

pub(super) async fn add<R: AsyncBufRead + Unpin>(
    d: &Daemon,
    req: &Value,
    r: &mut R,
    w: &mut OwnedWriteHalf,
) -> Result<()> {
    let err = |e: String| json!({ "error": e });
    let code = req["code"].as_str().unwrap_or_default().trim().to_string();
    if code.is_empty() {
        return send(w, &err("no pairing code".into())).await;
    }
    let transport = req["transport"].as_str().map(str::to_string);
    let peer_lite = strs(&req["lite"]);
    let peer_iroh = req["ticket"].as_str().map(str::to_string);
    let join = PeerJoin {
        code,
        name_there: req["name_there"].as_str().unwrap_or_default().to_string(),
        name_here: req["name_here"].as_str().unwrap_or_default().to_string(),
        iroh: Some(d.ticket().encode()),
        lite: d.lite_dial_addrs().iter().map(|a| a.to_string()).collect(),
        peer_lite: peer_lite.clone(),
        peer_iroh: peer_iroh.clone(),
        transport,
    };
    let (otx, orx) = oneshot::channel::<Offered>();
    let (dtx, drx) = oneshot::channel::<std::result::Result<Decision, String>>();
    let decide = move |o: Offered| async move {
        let _ = otx.send(o);
        drx.await
            .unwrap_or_else(|_| Err("nobody here to approve the pairing".into()))
    };
    let pairing = async {
        if let Some(t) = &peer_iroh {
            let t = Ticket::decode(t)?;
            d.pair_peer_iroh(t.addr.clone(), &join, decide).await
        } else {
            let host = EndpointId::from_str(req["host"].as_str().unwrap_or_default())
                .map_err(|e| anyhow::anyhow!("bad host id: {e}"))?;
            let addr: SocketAddr = peer_lite
                .first()
                .ok_or_else(|| anyhow::anyhow!("no ticket and no lite address"))?
                .parse()?;
            d.pair_peer_lite(addr, host, &join, decide).await
        }
    };
    tokio::pin!(pairing);
    let mut orx = Some(orx);
    let mut dtx = Some(dtx);
    let out = loop {
        tokio::select! {
            res = &mut pairing => break res,
            o = async { orx.as_mut().unwrap().await }, if orx.is_some() => {
                orx = None;
                let Ok(o) = o else { continue };
                send(w, &json!({"offered": {
                    "host": o.host, "name": o.name, "mode": o.mode, "expires": o.expires,
                }}))
                .await?;
                let mut line = String::new();
                let answer = match r.read_line(&mut line).await {
                    Ok(n) if n > 0 => {
                        let v: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
                        decision_of(&v)
                    }
                    _ => Err("nobody here to approve the pairing".into()),
                };
                if let Some(tx) = dtx.take() {
                    let _ = tx.send(answer);
                }
            }
        }
    };
    match out {
        Ok(p) => send(w, &json!({ "paired": p })).await,
        Err(e) => send(w, &err(format!("{e:#}"))).await,
    }
}

/// The client's answer to `offered`.
fn decision_of(v: &Value) -> std::result::Result<Decision, String> {
    if let Some(why) = v["deny"].as_str() {
        return Err(why.to_string());
    }
    let granted: PeerMode = v["granted"]
        .as_str()
        .ok_or("declined")?
        .parse()
        .map_err(|e: anyhow::Error| e.to_string())?;
    Ok(Decision {
        granted,
        projects: projects_of(&v["projects"])?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_ctl_decision_parses_grant_and_deny() {
        let d = decision_of(&json!({"granted": "control", "projects": ["web"]})).unwrap();
        assert_eq!(d.granted, PeerMode::Control);
        assert_eq!(d.projects, vec!["web".to_string()]);
        assert_eq!(
            decision_of(&json!({"deny": "no thanks"})).unwrap_err(),
            "no thanks"
        );
        assert!(decision_of(&json!({"granted": "full"})).is_err());
        assert!(decision_of(&json!({"granted": "read-only", "projects": ["../x"]})).is_err());
    }
}
