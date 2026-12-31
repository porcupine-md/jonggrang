//! The pairing URI against the vectors every SDK shares
//! (docs/api/pair-uri-vectors.json).

use jonggrang_sdk::{PairTarget, PairUri, PairUriError, Ticket};
use serde_json::Value;

fn vectors() -> Value {
    let p = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/api/pair-uri-vectors.json"
    );
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn opt(v: &Value) -> Option<&str> {
    v.as_str()
}

#[test]
fn valid_vectors_parse_and_round_trip() {
    for v in vectors()["valid"].as_array().unwrap() {
        let about = v["about"].as_str().unwrap();
        let want = &v["want"];
        let u =
            PairUri::parse(v["uri"].as_str().unwrap()).unwrap_or_else(|e| panic!("{about}: {e}"));
        assert_eq!(u.code, want["code"].as_str().unwrap(), "{about}");
        assert_eq!(u.mode.map(|m| m.as_str()), opt(&want["mode"]), "{about}");
        assert_eq!(u.name.as_deref(), opt(&want["name"]), "{about}");
        assert_eq!(u.expires, want["expires"].as_u64(), "{about}");
        let strs = |k: &str| -> Vec<String> {
            want[k]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s.as_str().unwrap().to_string())
                .collect()
        };
        match (&u.target, want["transport"].as_str().unwrap()) {
            (PairTarget::Iroh { ticket, addrs, ws }, "iroh") => {
                // The shared vectors give lite addresses only to lite URIs.
                assert!(addrs.is_empty() && ws.is_empty(), "{about}");
                assert_eq!(ticket, want["ticket"].as_str().unwrap(), "{about}");
                let t: Ticket = ticket.parse().unwrap();
                assert_eq!(t.encode(), *ticket);
            }
            (PairTarget::Lite { host, addrs, ws }, "lite") => {
                assert_eq!(host, want["host"].as_str().unwrap(), "{about}");
                assert_eq!(*addrs, strs("addrs"), "{about}");
                assert_eq!(*ws, strs("ws"), "{about}");
                for a in addrs.iter().chain(ws) {
                    a.parse::<jonggrang_sdk::LiteAddr>().unwrap();
                }
            }
            (t, w) => panic!("{about}: got {t:?}, want {w}"),
        }
        // What this SDK writes parses back to the same value.
        assert_eq!(PairUri::parse(&u.to_uri()).unwrap(), u, "{about}");
    }
}

#[test]
fn invalid_vectors_are_refused_with_their_class() {
    for v in vectors()["invalid"].as_array().unwrap() {
        let about = v["about"].as_str().unwrap();
        let e = PairUri::parse(v["uri"].as_str().unwrap()).expect_err(about);
        let class = match e {
            PairUriError::Scheme => "scheme",
            PairUriError::NoVersion | PairUriError::Version(_) => "version",
            PairUriError::Missing(_) => "missing",
            PairUriError::Invalid(_) => "invalid",
        };
        assert_eq!(class, v["error"].as_str().unwrap(), "{about}: {e}");
    }
}

#[tokio::test]
async fn pair_from_uri_refuses_a_bad_uri_and_reports_an_unreachable_lite_host() {
    let c = jonggrang_sdk::Client::new(jonggrang_sdk::DeviceKey::generate());
    let e = c.pair_from_uri("https://x", "t").await.unwrap_err();
    assert!(matches!(e, jonggrang_sdk::Error::Invalid(_)), "{e}");
    // Nothing listens on port 1 of loopback: every address is tried and the
    // last unreachable error comes back.
    let host = "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c";
    let uri = format!(
        "jonggrang://pair?v=1&lite=1&host={host}&addr=127.0.0.1:1&ws=ws://127.0.0.1:1/jonggrang-lite/1&code=A"
    );
    let e = c.pair_from_uri(&uri, "t").await.unwrap_err();
    assert!(matches!(e, jonggrang_sdk::Error::Unreachable(_)), "{e}");
}
