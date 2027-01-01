//! `jonggrang peer` against two in-process tunnel daemons (relays off,
//! 127.0.0.1, sandbox tunnel dirs, their own control sockets): never the
//! user's tunnel. The CLI functions run as they do for `peer invite` /
//! `peer add`, minus the prompts and the agent check.

use super::*;
use jg_tunnel::daemon::{Daemon, DaemonConfig};
use jg_tunnel::{tokio, Relay};

struct Host {
    _d: Daemon,
    dir: TunnelDir,
}

fn host(rt: &tokio::runtime::Runtime, base: &std::path::Path, name: &str, lite: bool) -> Host {
    let dir = TunnelDir::new(base.join(name).join("tunnel"));
    dir.ensure().unwrap();
    let mut cfg = DaemonConfig::new(dir.clone());
    cfg.relay = Relay::Disabled;
    cfg.address_lookup = false;
    cfg.mdns = false;
    cfg.bind_addr = Some("127.0.0.1:0".parse().unwrap());
    cfg.peer_name = name.into();
    if lite {
        cfg.lite = vec!["127.0.0.1:0".parse().unwrap()];
    }
    let sock = dir.ctl_socket();
    let d = rt.block_on(async {
        let listener = ctl::bind(&sock).unwrap();
        let d = Daemon::start(cfg).await.unwrap();
        tokio::spawn(ctl::serve(d.clone(), listener));
        d
    });
    Host { _d: d, dir }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

/// A invites (control on `api`), B adds and grants read-only on `web`.
fn pair(lite: bool, via_uri: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let rt = runtime();
    let a = host(&rt, tmp.path(), "ay", lite);
    let b = host(&rt, tmp.path(), "bee", lite);

    let inv = Invite::open(
        &a.dir,
        &InviteOpts {
            known_as: None,
            mode: PeerMode::Control,
            projects: vec!["api".into()],
            expires: None,
            lite,
        },
    )
    .unwrap();
    let offer = inv.offer.clone();
    let uri = offer["uri"].as_str().unwrap().to_string();
    assert!(
        uri.starts_with("jonggrang://pair?") && uri.ends_with("&peer=1"),
        "{uri}"
    );
    let waiter = std::thread::spawn(move || {
        inv.wait(|req| {
            assert_eq!(req["peer"], true);
            (true, "ok".into())
        })
        .unwrap()
    });

    let mut o = if via_uri {
        add_opts(Some(&uri), None, None, None).unwrap()
    } else if lite {
        let addr = offer["lite"][0].as_str().unwrap();
        let host_id = offer["host_id"].as_str().unwrap();
        add_opts(None, Some(addr), Some(host_id), Some("ay".into())).unwrap()
    } else {
        add_opts(offer["ticket"].as_str(), None, None, Some("ay".into())).unwrap()
    };
    assert_eq!(o.name_here, "ay", "the URI carries A's name");
    assert_eq!(o.transport.as_deref(), lite.then_some("lite"));
    o.code = o
        .code_in_uri
        .clone()
        .unwrap_or_else(|| offer["code"].as_str().unwrap().into());
    let peer = add_with(&b.dir, &o, |off| {
        assert_eq!(off["mode"], "control");
        assert_eq!(off["name"], "ay");
        Ok((PeerMode::ReadOnly, vec!["web".into()]))
    })
    .unwrap();
    assert_eq!(peer["name"], "ay");
    assert_eq!(peer["granted"], "read-only");
    assert_eq!(peer["received"], "control");

    let got = waiter.join().unwrap();
    assert_eq!(got["paired"], true, "{got}");
    assert_eq!(got["peer"]["granted"], "control");
    assert_eq!(got["peer"]["received"], "read-only");
    assert_eq!(got["peer"]["projects"], json!(["api"]));

    // list: both sides, with the daemon's view.
    let ra = rows(&a.dir).unwrap();
    assert_eq!(ra.len(), 1);
    assert_eq!(ra[0]["daemon"], true);
    assert_eq!(ra[0]["state"], "active");
    assert!(ra[0]["queued"].is_u64(), "{}", ra[0]);
    let rb = rows(&b.dir).unwrap();
    assert_eq!(rb[0]["name"], "ay");
    assert_eq!(rb[0]["transport"], if lite { "lite" } else { "iroh" });
    assert!(list_text(&rb).contains("ay"));

    // mode, scope, log, remove on A.
    let bee = ra[0]["name"].as_str().unwrap().to_string();
    let v = set_mode(&a.dir, &bee, PeerMode::ReadOnly).unwrap();
    assert_eq!(
        (v["was"].as_str(), v["daemon_notified"].as_bool()),
        (Some("control"), Some(true))
    );
    let v = set_scope(&a.dir, &bee, Some(vec!["api".into(), "docs".into()]), None).unwrap();
    assert_eq!(v["projects"], json!(["api", "docs"]));
    assert_eq!(v["agents"], false, "agents are not shared by default");
    let r = &rows(&a.dir).unwrap()[0];
    assert_eq!(
        (
            r["granted"].as_str(),
            r["projects"].clone(),
            r["agents"].clone()
        ),
        (Some("read-only"), json!(["api", "docs"]), json!(false))
    );
    // --agents alone keeps the projects.
    let v = set_scope(&a.dir, &bee, None, Some(true)).unwrap();
    assert_eq!(
        (
            v["projects"].clone(),
            v["agents"].clone(),
            v["was_agents"].clone()
        ),
        (json!(["api", "docs"]), json!(true), json!(false))
    );
    let rs = rows(&a.dir).unwrap();
    assert_eq!(rs[0]["agents"], true);
    assert!(
        list_text(&rs).contains("api,docs +agents"),
        "{}",
        list_text(&rs)
    );
    let ev: Vec<String> = log(&a.dir, 50)
        .unwrap()
        .into_iter()
        .map(|e| e.event)
        .collect();
    for e in ["pair", "mode", "scope"] {
        assert!(ev.iter().any(|x| x == e), "{e} in {ev:?}");
    }
    assert_eq!(log(&a.dir, 1).unwrap().len(), 1);
    let v = remove(&a.dir, &bee).unwrap();
    assert_eq!(v["name"], bee.as_str());
    assert_eq!(v["revoke"], "pending");
    // Until B acks the revoke, it is listed as removing (not as a peer).
    let left: Vec<Value> = rows(&a.dir)
        .unwrap()
        .into_iter()
        .filter(|r| r["state"] != super::REMOVING)
        .collect();
    assert!(left.is_empty(), "{left:?}");
    assert!(remove(&a.dir, &bee).is_err());
}

#[test]
fn peer_invite_and_add_over_iroh_with_ticket() {
    pair(false, false);
}

#[test]
fn peer_invite_and_add_over_iroh_with_uri() {
    pair(false, true);
}

#[test]
fn peer_invite_and_add_over_lite() {
    pair(true, false);
}

#[test]
fn peer_add_declined_tells_the_inviting_side() {
    let tmp = tempfile::tempdir().unwrap();
    let rt = runtime();
    let a = host(&rt, tmp.path(), "ay", false);
    let b = host(&rt, tmp.path(), "bee", false);
    let inv = Invite::open(
        &a.dir,
        &InviteOpts {
            known_as: None,
            mode: PeerMode::ReadOnly,
            projects: vec![],
            expires: None,
            lite: false,
        },
    )
    .unwrap();
    let offer = inv.offer.clone();
    let waiter = std::thread::spawn(move || inv.wait(|_| (true, "ok".into())).unwrap());
    let mut o = add_opts(offer["ticket"].as_str(), None, None, Some("ay".into())).unwrap();
    o.code = offer["code"].as_str().unwrap().into();
    let e = add_with(&b.dir, &o, |_| Err("not today".into())).unwrap_err();
    assert!(format!("{e:#}").contains("not today"), "{e:#}");
    let got = waiter.join().unwrap();
    assert_eq!(got["paired"], false);
    // Over iroh B closes right after its refusal, so A may only see "no
    // answer from the other side" (pair_iroh does not linger): not paired.
    assert!(
        got["reason"].as_str().is_some_and(|r| !r.is_empty()),
        "{got}"
    );
    assert!(rows(&a.dir).unwrap().is_empty() && rows(&b.dir).unwrap().is_empty());
}

#[test]
fn peer_commands_need_the_daemon() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = TunnelDir::new(tmp.path().join("tunnel"));
    let opts = InviteOpts {
        known_as: None,
        mode: PeerMode::ReadOnly,
        projects: vec![],
        expires: None,
        lite: false,
    };
    let e = Invite::open(&dir, &opts).err().unwrap().to_string();
    assert!(e.contains("jonggrang tunnel up"), "{e}");
    assert!(rows(&dir).unwrap().is_empty());
}

#[test]
fn peer_access_commands_refuse_agents() {
    assert!(refuse_agent_with(None, "add").is_ok());
    assert!(refuse_agent_with(Some(""), "add").is_ok());
    let e = refuse_agent_with(Some("a3"), "invite")
        .unwrap_err()
        .to_string();
    assert!(e.contains("peer invite") && e.contains("a3"), "{e}");
}

#[test]
fn peer_add_arguments() {
    assert_eq!(name_from("My Laptop.local"), "my-laptop-local");
    assert_eq!(name_from("…"), "peer");
    assert_eq!(lite_addr("127.0.0.1").unwrap().port(), 7394);
    assert_eq!(lite_addr("127.0.0.1:9").unwrap().port(), 9);
    assert_eq!(lite_addr("[::1]").unwrap().port(), 7394);
    let device = "jonggrang://pair?v=1&host=0000000000000000000000000000000000000000000000000000000000000000&lite=1&addr=127.0.0.1:7394&code=ABCD-EFGH";
    if let Err(e) = add_opts(Some(device), None, None, None) {
        let e = e.to_string();
        assert!(e.contains("peer=1") || e.contains("URI"), "{e}");
    } else {
        panic!("a device URI must not add a peer");
    }
    assert!(add_opts(None, Some("127.0.0.1"), Some("nothex"), None).is_err());
    assert!(add_opts(Some("garbage"), None, None, None).is_err());
    assert!(check_projects(vec!["a,b".into(), "a".into()]).unwrap() == ["a", "b"]);
    assert!(check_projects(vec!["../x".into()]).is_err());
}

#[test]
fn peer_cli_parses() {
    use clap::Parser;
    #[derive(Parser)]
    struct T {
        #[command(subcommand)]
        c: PeerCmd,
    }
    let t = T::try_parse_from([
        "t",
        "invite",
        "--mode",
        "control",
        "--project",
        "a",
        "--lite",
    ])
    .unwrap();
    assert!(matches!(t.c, PeerCmd::Invite { lite: true, .. }));
    assert!(
        T::try_parse_from(["t", "add"]).is_err(),
        "add needs a target or --lite"
    );
    assert!(
        T::try_parse_from(["t", "add", "--lite", "1.2.3.4"]).is_err(),
        "--lite needs --host"
    );
    assert!(T::try_parse_from(["t", "add", "--lite", "1.2.3.4", "--host", "x"]).is_ok());
    assert!(
        T::try_parse_from(["t", "scope", "p"]).is_err(),
        "scope needs --project or --agents"
    );
    let t = T::try_parse_from(["t", "scope", "p", "--agents", "on"]).unwrap();
    assert!(matches!(
        t.c,
        PeerCmd::Scope {
            agents: Some(true),
            ..
        }
    ));
    let t = T::try_parse_from(["t", "scope", "p", "--project", "a", "--agents", "off"]).unwrap();
    assert!(matches!(
        t.c,
        PeerCmd::Scope {
            agents: Some(false),
            ..
        }
    ));
    assert!(T::try_parse_from(["t", "scope", "p", "--agents", "maybe"]).is_err());
    assert!(T::try_parse_from(["t", "log", "-n", "3"]).is_ok());
    assert!(T::try_parse_from(["t", "rename", "a", "b"]).is_ok());
    assert!(T::try_parse_from(["t", "rename", "a"]).is_err());
    assert!(T::try_parse_from(["t", "invite", "--as", "me"]).is_ok());
}

/// `peer invite --as` / `peer add --as` pick the names each side gets;
/// `peer rename` renames here only and refuses a taken name.
#[test]
fn peer_as_names_and_rename() {
    let tmp = tempfile::tempdir().unwrap();
    let rt = runtime();
    let a = host(&rt, tmp.path(), "ay", false);
    let b = host(&rt, tmp.path(), "bee", false);
    let inv = Invite::open(
        &a.dir,
        &InviteOpts {
            known_as: Some("ay-laptop".into()),
            mode: PeerMode::ReadOnly,
            ..Default::default()
        },
    )
    .unwrap();
    let offer = inv.offer.clone();
    assert_eq!(offer["name"], "ay-laptop");
    let waiter = std::thread::spawn(move || inv.wait(|_| (true, "ok".into())).unwrap());
    // No --name: B calls A what A asked for.
    let mut o = add_opts(offer["ticket"].as_str(), None, None, None).unwrap();
    assert_eq!(o.name_here, "");
    o.name_there = "bee-desk".into();
    o.code = offer["code"].as_str().unwrap().into();
    let peer = add_with(&b.dir, &o, |_| Ok((PeerMode::ReadOnly, vec![]))).unwrap();
    assert_eq!(peer["name"], "ay-laptop");
    let got = waiter.join().unwrap();
    assert_eq!(got["paired"], true, "{got}");
    assert_eq!(got["peer"]["name"], "bee-desk");

    let v = rename(&b.dir, "ay-laptop", "ay2").unwrap();
    assert_eq!(
        (v["was"].as_str(), v["name"].as_str()),
        (Some("ay-laptop"), Some("ay2"))
    );
    assert_eq!(rows(&b.dir).unwrap()[0]["name"], "ay2");
    assert!(rename(&b.dir, "ay2", "Bad Name!").is_err());
    assert!(rename(&b.dir, "nobody", "x").is_err());
    assert!(log(&b.dir, 50).unwrap().iter().any(|e| e.event == "rename"));
}
