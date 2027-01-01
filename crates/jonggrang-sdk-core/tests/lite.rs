//! The lite handshake: both sides in one test, interop with snow (the
//! reference Noise implementation) in both directions, a pinned vector and
//! the encoded sizes.

use jonggrang_sdk_core::lite::{
    ed25519_public, frame_message, take_message, x25519_public, x25519_secret, Hello, Initiator,
    LiteError, Record, Reply, Responder, HELLO_OVERHEAD, MIN_RECORD, PROLOGUE, REPLY_OVERHEAD,
    TAG_LEN,
};
use jonggrang_sdk_core::{close, StreamKind, STREAM_HEADER};

const DEVICE_SEED: [u8; 32] = [0x11; 32];
const HOST_SEED: [u8; 32] = [0x22; 32];
const DEVICE_E: [u8; 32] = [0x33; 32];
const HOST_E: [u8; 32] = [0x44; 32];
const NOISE: &str = "Noise_IK_25519_ChaChaPoly_SHA256";

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Runs a full handshake; returns (msg1, msg2, device transport, host transport).
fn handshake(
    kind: StreamKind,
) -> (
    Vec<u8>,
    Vec<u8>,
    jonggrang_sdk_core::lite::Transport,
    jonggrang_sdk_core::lite::Transport,
) {
    let host_id = ed25519_public(&HOST_SEED);
    let mut dev = Initiator::new(&DEVICE_SEED, &host_id, DEVICE_E).unwrap();
    let m1 = dev.hello(kind, 2048).unwrap();
    let mut host = Responder::new(&HOST_SEED, HOST_E);
    let hello = host.read_hello(&m1).unwrap();
    assert_eq!(hello.device_id, ed25519_public(&DEVICE_SEED));
    assert_eq!(hello.kind(), Some(kind));
    assert_eq!(hello.max_record, 2048);
    let (m2, ht) = host.reply(&Reply::accept(4096)).unwrap();
    let dt = dev.finish(&m2).unwrap();
    (m1, m2, dt, ht.unwrap())
}

#[test]
fn both_sides_agree_and_exchange_records() {
    let (m1, m2, mut dt, mut ht) = handshake(StreamKind::Operator);
    assert_eq!(dt.handshake_hash(), ht.handshake_hash());
    // Sizes: msg1 = e + enc(s) + enc(hello); msg2 = e + enc(reply).
    let alpn = StreamKind::Operator.alpn().len();
    assert_eq!(m1.len(), HELLO_OVERHEAD + 36 + alpn);
    assert_eq!(m1.len(), 152);
    assert_eq!(m2.len(), REPLY_OVERHEAD + 6);
    assert_eq!(m2.len(), 54);
    // Each side sends at most what the other announced.
    assert_eq!(dt.max_data(), 4096 - TAG_LEN - 1);
    assert_eq!(ht.max_data(), 2048 - TAG_LEN - 1);
    assert_eq!(dt.max_receive(), 2048);

    // Device to host: the stream header and a JSON-RPC line.
    let mut wire = Vec::new();
    dt.seal_data(STREAM_HEADER, &mut wire).unwrap();
    let line = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\",\"params\":{}}\n";
    dt.seal_data(line, &mut wire).unwrap();
    assert_eq!(
        wire.len(),
        2 + 1 + 4 + TAG_LEN + 2 + 1 + line.len() + TAG_LEN
    );
    let mut got = Vec::new();
    let mut buf = &mut wire[..];
    while let Some((s, e)) = take_message(buf) {
        let (msg, rest) = buf.split_at_mut(e);
        match ht.open(&mut msg[s..]).unwrap() {
            Record::Data(d) => got.extend_from_slice(d),
            r => panic!("{r:?}"),
        }
        buf = rest;
    }
    assert_eq!(&got[..4], STREAM_HEADER);
    assert_eq!(&got[4..], line);

    // Host to device: a big payload splits at the device's max record.
    let big = vec![7u8; 5000];
    let mut wire = Vec::new();
    ht.seal_data(&big, &mut wire).unwrap();
    ht.seal_close(close::REVOKED, "revoked by the host", &mut wire)
        .unwrap();
    let mut got = Vec::new();
    let mut closed = None;
    let mut buf = &mut wire[..];
    while let Some((s, e)) = take_message(buf) {
        assert!(e - s <= 2048);
        let (msg, rest) = buf.split_at_mut(e);
        match dt.open(&mut msg[s..]).unwrap() {
            Record::Data(d) => got.extend_from_slice(d),
            Record::Close { code, reason } => closed = Some((code, reason.to_string())),
            other => panic!("unexpected {other:?}"),
        }
        buf = rest;
    }
    assert_eq!(got, big);
    assert_eq!(closed, Some((close::REVOKED, "revoked by the host".into())));

    // A tampered record fails, and so does a replayed one.
    let mut wire = Vec::new();
    dt.seal_data(b"x", &mut wire).unwrap();
    let mut replay = wire.clone();
    wire[5] ^= 1;
    assert_eq!(ht.open(&mut wire[2..]), Err(LiteError::Decrypt));
    // A failed record does not move the nonce: the genuine one still opens.
    let mut again = replay.clone();
    assert_eq!(ht.open(&mut replay[2..]).unwrap(), Record::Data(b"x"));
    assert_eq!(ht.open(&mut again[2..]), Err(LiteError::Decrypt));
}

#[test]
fn refusals_and_wrong_keys() {
    let host_id = ed25519_public(&HOST_SEED);
    // The host refuses: the device gets the code and reason.
    let mut dev = Initiator::new(&DEVICE_SEED, &host_id, DEVICE_E).unwrap();
    let m1 = dev.hello(StreamKind::Term, MIN_RECORD).unwrap();
    let mut host = Responder::new(&HOST_SEED, HOST_E);
    host.read_hello(&m1).unwrap();
    let (m2, t) = host
        .reply(&Reply::refuse(close::REFUSED, "not paired"))
        .unwrap();
    assert!(t.is_none());
    assert_eq!(
        dev.finish(&m2).err(),
        Some(LiteError::Refused {
            code: close::REFUSED,
            reason: "not paired".into()
        })
    );

    // The device dials the wrong host id: the real host cannot decrypt.
    let other = ed25519_public(&[0x55; 32]);
    let mut dev = Initiator::new(&DEVICE_SEED, &other, DEVICE_E).unwrap();
    let m1 = dev.hello(StreamKind::Operator, MIN_RECORD).unwrap();
    let mut host = Responder::new(&HOST_SEED, HOST_E);
    assert_eq!(host.read_hello(&m1), Err(LiteError::Decrypt));

    // A tampered first message fails.
    let mut dev = Initiator::new(&DEVICE_SEED, &host_id, DEVICE_E).unwrap();
    let mut m1 = dev.hello(StreamKind::Operator, MIN_RECORD).unwrap();
    let last = m1.len() - 1;
    m1[last] ^= 1;
    assert_eq!(
        Responder::new(&HOST_SEED, HOST_E).read_hello(&m1),
        Err(LiteError::Decrypt)
    );
    assert_eq!(
        Responder::new(&HOST_SEED, HOST_E).read_hello(&m1[..40]),
        Err(LiteError::Truncated)
    );
    // An invalid host id is refused before anything is sent.
    assert!(matches!(
        Initiator::new(&DEVICE_SEED, &[0u8; 32], DEVICE_E),
        Err(LiteError::BadKey)
    ));
}

/// A device that claims another device id than the static key it proves
/// is refused (here built with snow, which lets the payload say anything).
#[test]
fn claimed_id_must_match_the_static_key() {
    let host_x = x25519_public(&ed25519_public(&HOST_SEED)).unwrap();
    let dev_x = x25519_secret(&DEVICE_SEED);
    let mut snow_dev = snow::Builder::new(NOISE.parse().unwrap())
        .local_private_key(&dev_x)
        .unwrap()
        .remote_public_key(&host_x)
        .unwrap()
        .prologue(PROLOGUE)
        .unwrap()
        .build_initiator()
        .unwrap();
    let lie = Hello {
        device_id: ed25519_public(&[0x66; 32]),
        max_record: MIN_RECORD,
        alpn: StreamKind::Operator.alpn().to_vec(),
        flags: 0,
    }
    .encode()
    .unwrap();
    let mut m1 = vec![0u8; 1024];
    let n = snow_dev.write_message(&lie, &mut m1).unwrap();
    assert_eq!(
        Responder::new(&HOST_SEED, HOST_E).read_hello(&m1[..n]),
        Err(LiteError::BadIdentity)
    );
}

/// Our initiator against snow's responder, and snow's initiator against
/// our responder, with fixed ephemerals: the bytes are identical, so the
/// handshake is standard Noise_IK.
#[test]
fn interop_with_snow_and_pinned_vector() {
    let host_x_secret = x25519_secret(&HOST_SEED);
    let host_x_public = x25519_public(&ed25519_public(&HOST_SEED)).unwrap();
    let dev_x_secret = x25519_secret(&DEVICE_SEED);

    // Ours -> snow.
    let mut dev = Initiator::new(&DEVICE_SEED, &ed25519_public(&HOST_SEED), DEVICE_E).unwrap();
    let m1 = dev.hello(StreamKind::Operator, 2048).unwrap();
    let mut snow_host = snow::Builder::new(NOISE.parse().unwrap())
        .local_private_key(&host_x_secret)
        .unwrap()
        .prologue(PROLOGUE)
        .unwrap()
        .fixed_ephemeral_key_for_testing_only(&HOST_E)
        .build_responder()
        .unwrap();
    let mut payload = vec![0u8; 1024];
    let n = snow_host.read_message(&m1, &mut payload).unwrap();
    let hello = Hello::decode(&payload[..n]).unwrap();
    assert_eq!(hello.device_id, ed25519_public(&DEVICE_SEED));
    assert_eq!(
        x25519_public(&hello.device_id).unwrap(),
        snow_host.get_remote_static().unwrap()
    );
    let mut m2 = vec![0u8; 1024];
    let n = snow_host
        .write_message(&Reply::accept(4096).encode(), &mut m2)
        .unwrap();
    let mut dt = dev.finish(&m2[..n]).unwrap();
    assert_eq!(&dt.handshake_hash()[..], snow_host.get_handshake_hash());
    let mut snow_t = snow_host.into_transport_mode().unwrap();
    let mut wire = Vec::new();
    dt.seal_data(b"hello snow", &mut wire).unwrap();
    let mut pt = vec![0u8; 1024];
    let n = snow_t.read_message(&wire[2..], &mut pt).unwrap();
    assert_eq!(&pt[..n], b"\x00hello snow");

    // snow -> ours, same keys and ephemerals: byte-identical messages.
    let mut snow_dev = snow::Builder::new(NOISE.parse().unwrap())
        .local_private_key(&dev_x_secret)
        .unwrap()
        .remote_public_key(&host_x_public)
        .unwrap()
        .prologue(PROLOGUE)
        .unwrap()
        .fixed_ephemeral_key_for_testing_only(&DEVICE_E)
        .build_initiator()
        .unwrap();
    let hello = Hello {
        device_id: ed25519_public(&DEVICE_SEED),
        max_record: 2048,
        alpn: StreamKind::Operator.alpn().to_vec(),
        flags: 0,
    };
    let mut sm1 = vec![0u8; 1024];
    let n = snow_dev
        .write_message(&hello.encode().unwrap(), &mut sm1)
        .unwrap();
    assert_eq!(&sm1[..n], &m1[..], "msg1 is standard Noise_IK");
    let mut host = Responder::new(&HOST_SEED, HOST_E);
    host.read_hello(&sm1[..n]).unwrap();
    let (m2b, ht) = host.reply(&Reply::accept(4096)).unwrap();
    assert_eq!(&m2b[..], &m2[..m2b.len()], "msg2 is standard Noise_IK");
    let mut out = vec![0u8; 1024];
    snow_dev.read_message(&m2b, &mut out).unwrap();
    let mut ht = ht.unwrap();
    let mut snow_t = snow_dev.into_transport_mode().unwrap();
    let mut ct = vec![0u8; 1024];
    let n = snow_t.write_message(b"\x00from snow", &mut ct).unwrap();
    assert_eq!(ht.open(&mut ct[..n]).unwrap(), Record::Data(b"from snow"));

    // Pinned: a change to the handshake shows up here.
    let mut framed = Vec::new();
    frame_message(&m1, &mut framed).unwrap();
    assert_eq!(&framed[..2], &[0, 152]);
    assert_eq!(hex(dt.handshake_hash()), PINNED_HASH);
}

const PINNED_HASH: &str = "206ecad0403285f1cff0ed93b23b5b603bdd7ab78fb4be6e7d411b1eb415462c";

/// The vectors the C SDK checks byte for byte (sdk/c/tests/lite_vectors.txt):
/// keys, both handshake messages (accepted and refused), the handshake hash
/// and records both ways. Regenerate after a deliberate change with
/// `JG_BLESS=1 cargo test -p jonggrang-sdk-core --test lite`.
#[test]
fn shared_vectors_with_the_c_sdk() {
    const FILE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/c/tests/lite_vectors.txt"
    );
    let host_id = ed25519_public(&HOST_SEED);
    let mut lines = vec![
        "# Lite handshake vectors shared by jonggrang-sdk-core (tests/lite.rs) and the C SDK."
            .to_string(),
        "# Generated by shared_vectors_with_the_c_sdk; do not edit by hand.".to_string(),
    ];
    let mut put = |k: &str, v: &[u8]| lines.push(format!("{k}={}", hex(v)));
    put("device_seed", &DEVICE_SEED);
    put("host_seed", &HOST_SEED);
    put("device_ephemeral", &DEVICE_E);
    put("host_ephemeral", &HOST_E);
    put("device_id", &ed25519_public(&DEVICE_SEED));
    put("host_id", &host_id);
    put("device_x25519_secret", &x25519_secret(&DEVICE_SEED));
    put("host_x25519_public", &x25519_public(&host_id).unwrap());
    put("alpn", StreamKind::Operator.alpn());
    let (m1, m2, mut dt, mut ht) = handshake(StreamKind::Operator);
    put("hello", &m1);
    put("reply", &m2);
    put("handshake_hash", dt.handshake_hash());
    let mut wire = Vec::new();
    let mut first = STREAM_HEADER.to_vec();
    first.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n");
    dt.seal_data(&first, &mut wire).unwrap();
    put("device_data_plain", &first);
    put("device_data_record", &wire);
    let answer = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n";
    let mut wire = Vec::new();
    ht.seal_data(answer, &mut wire).unwrap();
    put("host_data_plain", answer);
    put("host_data_record", &wire);
    let mut wire = Vec::new();
    ht.seal_close(close::REVOKED, "revoked by the host", &mut wire)
        .unwrap();
    put("host_close_record", &wire);
    // A refusal on the same keys.
    let mut dev = Initiator::new(&DEVICE_SEED, &host_id, DEVICE_E).unwrap();
    let m1 = dev.hello(StreamKind::Operator, 2048).unwrap();
    let mut host = Responder::new(&HOST_SEED, HOST_E);
    host.read_hello(&m1).unwrap();
    let (refused, none) = host.reply(&Reply::refuse(1, "not paired")).unwrap();
    assert!(none.is_none());
    put("refused_reply", &refused);
    let mut text = lines.join("\n");
    text.push('\n');
    if std::env::var_os("JG_BLESS").is_some() {
        std::fs::write(FILE, &text).unwrap();
    }
    let pinned = std::fs::read_to_string(FILE).expect("sdk/c/tests/lite_vectors.txt");
    assert_eq!(
        pinned, text,
        "the C SDK's vectors are stale: rerun with JG_BLESS=1"
    );
}
