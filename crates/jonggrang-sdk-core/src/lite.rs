//! The lite transport's handshake and records: how a device that cannot
//! run iroh (an ESP32 on the LAN or a VPN) authenticates with its ed25519
//! device key and encrypts one stream over a plain TCP connection.
//!
//! The handshake is standard `Noise_IK_25519_ChaChaPoly_SHA256` (Noise
//! revision 34) with the prologue [`PROLOGUE`]. Both static keys are the
//! peers' ed25519 keys converted to X25519 (the private scalar is the
//! clamped first half of SHA-512(seed), as in ed25519 itself; the public
//! key is the Edwards point mapped to Montgomery form). The device knows
//! the host's key from its ticket (the host id), so the handshake takes one
//! round trip:
//!
//! ```text
//! <- s                          (host static, from the ticket)
//! -> e, es, s, ss   Hello       device id, max record, ALPN of the stream kind
//! <- e, ee, se      Reply       close code (0: accepted), max record, reason
//! ```
//!
//! The host accepts a Hello only when its device id (an ed25519 public
//! key) maps to the X25519 static the handshake authenticated. Each
//! handshake message and each transport message is sent as
//! `[len u16 BE][message]`. After the handshake every message is one
//! encrypted [`Record`]; the stream inside carries [`crate::STREAM_HEADER`]
//! and the stream kind's protocol exactly as over iroh.
//!
//! Sans-I/O and deterministic: the caller supplies the ephemeral key bytes
//! from its random number generator (the ESP32's hardware RNG, `getrandom`
//! on a PC). Never reuse ephemeral bytes. Full spec: docs/protocol.md
//! ("Lite transport").

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use chacha20poly1305::aead::{AeadInOut, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce, Tag};
use curve25519_dalek::edwards::{CompressedEdwardsY, EdwardsPoint};
use curve25519_dalek::montgomery::MontgomeryPoint;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256, Sha512};
use zeroize::Zeroize;

use crate::proto::StreamKind;

/// The Noise protocol name.
pub const PROTOCOL_NAME: &[u8; 32] = b"Noise_IK_25519_ChaChaPoly_SHA256";
/// The prologue both sides mix in: a different value fails the handshake.
pub const PROLOGUE: &[u8] = b"jonggrang-lite/1";
/// Version byte that starts a [`Hello`].
pub const HELLO_VERSION: u8 = 1;
/// The AEAD tag on every encrypted message.
pub const TAG_LEN: usize = 16;
/// Longest Noise message (and the largest `max_record`).
pub const MAX_MESSAGE: usize = 65535;
/// Smallest `max_record` a peer may announce.
pub const MIN_RECORD: u16 = 1024;
/// Bytes of the first handshake message besides the Hello payload.
pub const HELLO_OVERHEAD: usize = 32 + 32 + TAG_LEN + TAG_LEN;
/// Bytes of the second handshake message besides the Reply payload.
pub const REPLY_OVERHEAD: usize = 32 + TAG_LEN;

const RECORD_DATA: u8 = 0;
const RECORD_CLOSE: u8 = 1;

/// Why a lite handshake or record failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiteError {
    /// A message is shorter than its fixed parts.
    Truncated,
    /// A message is longer than allowed.
    TooLarge(usize),
    /// Authentication failed: wrong keys, wrong prologue or tampered bytes.
    Decrypt,
    /// A public key is not a valid curve point, or a DH result is all zero
    /// (a low-order point).
    BadKey,
    /// The Hello's device id does not match the key the handshake proved.
    BadIdentity,
    /// A Hello, Reply or Record that does not parse.
    Malformed(&'static str),
    /// Too many messages on one key (2^64 - 1): reconnect.
    NonceExhausted,
    /// The host refused the stream: a close code from [`crate::close`] and
    /// its reason. Show the reason to the user.
    Refused {
        /// The close code.
        code: u32,
        /// The host's reason.
        reason: String,
    },
}

impl fmt::Display for LiteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LiteError::Truncated => f.write_str("lite message truncated"),
            LiteError::TooLarge(n) => write!(f, "lite message of {n} bytes is too large"),
            LiteError::Decrypt => f.write_str("lite handshake or record failed to authenticate"),
            LiteError::BadKey => f.write_str("invalid or low-order public key"),
            LiteError::BadIdentity => {
                f.write_str("the device id does not match the handshake's static key")
            }
            LiteError::Malformed(what) => write!(f, "malformed lite {what}"),
            LiteError::NonceExhausted => f.write_str("lite nonce exhausted; reconnect"),
            LiteError::Refused { code, reason } => write!(f, "refused ({code}): {reason}"),
        }
    }
}

impl core::error::Error for LiteError {}

type Result<T, E = LiteError> = core::result::Result<T, E>;

// --- keys ---

/// The X25519 private key of an ed25519 seed: the clamped first half of
/// SHA-512(seed), the same scalar ed25519 signs with.
pub fn x25519_secret(ed25519_seed: &[u8; 32]) -> [u8; 32] {
    let mut h = Sha512::digest(ed25519_seed);
    let mut s = [0u8; 32];
    s.copy_from_slice(&h[..32]);
    h.as_mut_slice().zeroize();
    s[0] &= 248;
    s[31] &= 127;
    s[31] |= 64;
    s
}

/// The ed25519 public key (the device or host id) of an ed25519 seed.
pub fn ed25519_public(ed25519_seed: &[u8; 32]) -> [u8; 32] {
    let mut s = x25519_secret(ed25519_seed);
    let p = EdwardsPoint::mul_base_clamped(s).compress().to_bytes();
    s.zeroize();
    p
}

/// The X25519 public key of an ed25519 public key (`None`: not a valid
/// point, or a low-order one).
pub fn x25519_public(ed25519_public: &[u8; 32]) -> Option<[u8; 32]> {
    let p = CompressedEdwardsY(*ed25519_public).decompress()?;
    if p.is_small_order() {
        return None;
    }
    Some(p.to_montgomery().to_bytes())
}

fn x25519_base(secret: &[u8; 32]) -> [u8; 32] {
    MontgomeryPoint::mul_base_clamped(*secret).to_bytes()
}

fn dh(secret: &[u8; 32], public: &[u8; 32]) -> Result<[u8; 32]> {
    let out = MontgomeryPoint(*public).mul_clamped(*secret).to_bytes();
    if out == [0u8; 32] {
        return Err(LiteError::BadKey);
    }
    Ok(out)
}

// --- Noise symmetric state ---

fn hmac(key: &[u8; 32], parts: &[&[u8]]) -> [u8; 32] {
    let mut m = <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("any key length");
    for p in parts {
        m.update(p);
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&m.finalize().into_bytes());
    out
}

/// Noise HKDF with two outputs.
fn hkdf2(ck: &[u8; 32], ikm: &[u8]) -> ([u8; 32], [u8; 32]) {
    let mut temp = hmac(ck, &[ikm]);
    let o1 = hmac(&temp, &[&[1]]);
    let o2 = hmac(&temp, &[&o1, &[2]]);
    temp.zeroize();
    (o1, o2)
}

struct CipherState {
    k: Option<[u8; 32]>,
    n: u64,
}

impl CipherState {
    fn new(k: Option<[u8; 32]>) -> Self {
        CipherState { k, n: 0 }
    }

    fn nonce(n: u64) -> Nonce {
        let mut b = [0u8; 12];
        b[4..].copy_from_slice(&n.to_le_bytes());
        Nonce::from(b)
    }

    /// Appends `ENCRYPT(k, n++, ad, pt)` to `out` (the plaintext without a key).
    fn encrypt(&mut self, ad: &[u8], pt: &[u8], out: &mut Vec<u8>) -> Result<()> {
        let Some(k) = self.k else {
            out.extend_from_slice(pt);
            return Ok(());
        };
        if self.n == u64::MAX {
            return Err(LiteError::NonceExhausted);
        }
        let start = out.len();
        out.extend_from_slice(pt);
        let tag = ChaCha20Poly1305::new(&Key::from(k))
            .encrypt_inout_detached(&Self::nonce(self.n), ad, (&mut out[start..]).into())
            .map_err(|_| LiteError::TooLarge(pt.len()))?;
        out.extend_from_slice(&tag);
        self.n += 1;
        Ok(())
    }

    /// Decrypts `buf` in place; the plaintext is `buf[..returned]`.
    fn decrypt(&mut self, ad: &[u8], buf: &mut [u8]) -> Result<usize> {
        let Some(k) = self.k else {
            return Ok(buf.len());
        };
        if self.n == u64::MAX {
            return Err(LiteError::NonceExhausted);
        }
        let len = buf.len().checked_sub(TAG_LEN).ok_or(LiteError::Truncated)?;
        let (msg, tag) = buf.split_at_mut(len);
        let tag = Tag::try_from(&tag[..]).map_err(|_| LiteError::Truncated)?;
        ChaCha20Poly1305::new(&Key::from(k))
            .decrypt_inout_detached(&Self::nonce(self.n), ad, msg.into(), &tag)
            .map_err(|_| LiteError::Decrypt)?;
        self.n += 1;
        Ok(len)
    }
}

impl Drop for CipherState {
    fn drop(&mut self) {
        if let Some(k) = self.k.as_mut() {
            k.zeroize();
        }
    }
}

struct Symmetric {
    ck: [u8; 32],
    h: [u8; 32],
    cs: CipherState,
}

impl Symmetric {
    fn new() -> Self {
        // The name is exactly HASHLEN bytes: h = name, ck = h.
        let mut s = Symmetric {
            ck: *PROTOCOL_NAME,
            h: *PROTOCOL_NAME,
            cs: CipherState::new(None),
        };
        s.mix_hash(PROLOGUE);
        s
    }

    fn mix_hash(&mut self, data: &[u8]) {
        let mut d = Sha256::new();
        d.update(self.h);
        d.update(data);
        self.h.copy_from_slice(&d.finalize());
    }

    fn mix_key(&mut self, mut ikm: [u8; 32]) {
        let (ck, k) = hkdf2(&self.ck, &ikm);
        ikm.zeroize();
        self.ck = ck;
        self.cs = CipherState::new(Some(k));
    }

    fn encrypt_and_hash(&mut self, pt: &[u8], out: &mut Vec<u8>) -> Result<()> {
        let start = out.len();
        let h = self.h;
        self.cs.encrypt(&h, pt, out)?;
        self.mix_hash(&out[start..]);
        Ok(())
    }

    fn decrypt_and_hash(&mut self, ct: &[u8]) -> Result<Vec<u8>> {
        let mut buf = ct.to_vec();
        let h = self.h;
        let n = self.cs.decrypt(&h, &mut buf)?;
        self.mix_hash(ct);
        buf.truncate(n);
        Ok(buf)
    }

    /// Split: the initiator's sending key, then the responder's.
    fn split(&self) -> (CipherState, CipherState) {
        let (k1, k2) = hkdf2(&self.ck, &[]);
        (CipherState::new(Some(k1)), CipherState::new(Some(k2)))
    }
}

impl Drop for Symmetric {
    fn drop(&mut self) {
        self.ck.zeroize();
    }
}

// --- handshake payloads ---

/// The device's first message, inside the encrypted handshake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hello {
    /// The device's ed25519 public key (its device id).
    pub device_id: [u8; 32],
    /// Largest transport message (ciphertext, without the length prefix)
    /// the device accepts: [`MIN_RECORD`] to [`MAX_MESSAGE`]. Size the
    /// receive buffer by it.
    pub max_record: u16,
    /// The stream kind's ALPN, e.g. `jonggrang/operator/1`.
    pub alpn: Vec<u8>,
}

impl Hello {
    /// The stream kind it asks for (`None`: an ALPN this side does not know).
    pub fn kind(&self) -> Option<StreamKind> {
        StreamKind::from_alpn(&self.alpn)
    }

    /// `[version u8][device id 32][max record u16 BE][alpn len u8][alpn]`.
    pub fn encode(&self) -> Result<Vec<u8>> {
        if self.max_record < MIN_RECORD {
            return Err(LiteError::Malformed("hello (max record below 1024)"));
        }
        let alpn_len =
            u8::try_from(self.alpn.len()).map_err(|_| LiteError::Malformed("hello (alpn)"))?;
        let mut out = Vec::with_capacity(36 + self.alpn.len());
        out.push(HELLO_VERSION);
        out.extend_from_slice(&self.device_id);
        out.extend_from_slice(&self.max_record.to_be_bytes());
        out.push(alpn_len);
        out.extend_from_slice(&self.alpn);
        Ok(out)
    }

    /// Parses [`Hello::encode`]'s bytes (trailing bytes are ignored: later
    /// versions of protocol 1 may append fields).
    pub fn decode(b: &[u8]) -> Result<Hello> {
        let bad = LiteError::Malformed("hello");
        if b.len() < 36 || b[0] != HELLO_VERSION {
            return Err(bad);
        }
        let mut device_id = [0u8; 32];
        device_id.copy_from_slice(&b[1..33]);
        let max_record = u16::from_be_bytes([b[33], b[34]]);
        let alpn_len = b[35] as usize;
        let alpn = b.get(36..36 + alpn_len).ok_or(bad.clone())?.to_vec();
        if max_record < MIN_RECORD {
            return Err(bad);
        }
        Ok(Hello {
            device_id,
            max_record,
            alpn,
        })
    }
}

/// The host's answer, inside the encrypted handshake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// 0: accepted; else a close code from [`crate::close`].
    pub code: u32,
    /// Largest transport message the host accepts (as [`Hello::max_record`]).
    pub max_record: u16,
    /// Why it was refused (empty when accepted).
    pub reason: String,
}

impl Reply {
    /// Accepted, with the host's largest record.
    pub fn accept(max_record: u16) -> Self {
        Reply {
            code: 0,
            max_record,
            reason: String::new(),
        }
    }

    /// Refused with this close code and reason.
    pub fn refuse(code: u32, reason: impl Into<String>) -> Self {
        Reply {
            code,
            max_record: MIN_RECORD,
            reason: reason.into(),
        }
    }

    /// `[code u32 BE][max record u16 BE][reason UTF-8]`.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(6 + self.reason.len());
        out.extend_from_slice(&self.code.to_be_bytes());
        out.extend_from_slice(&self.max_record.to_be_bytes());
        out.extend_from_slice(self.reason.as_bytes());
        out
    }

    /// Parses [`Reply::encode`]'s bytes.
    pub fn decode(b: &[u8]) -> Result<Reply> {
        let bad = LiteError::Malformed("reply");
        if b.len() < 6 {
            return Err(bad);
        }
        let code = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        let max_record = u16::from_be_bytes([b[4], b[5]]);
        let reason = core::str::from_utf8(&b[6..]).map_err(|_| bad.clone())?;
        if code == 0 && max_record < MIN_RECORD {
            return Err(bad);
        }
        Ok(Reply {
            code,
            max_record,
            reason: reason.into(),
        })
    }
}

// --- the handshake ---

fn read_key(b: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 32];
    k.copy_from_slice(&b[..32]);
    k
}

/// The device's side of the handshake.
pub struct Initiator {
    sym: Symmetric,
    s: [u8; 32],
    rs: [u8; 32],
    e: [u8; 32],
    device_id: [u8; 32],
    max_record: u16,
}

impl Initiator {
    /// A handshake from the device's ed25519 seed to the host whose id
    /// (ed25519 public key, from the ticket) is `host_id`. `ephemeral`:
    /// 32 fresh random bytes, never reused.
    pub fn new(device_seed: &[u8; 32], host_id: &[u8; 32], ephemeral: [u8; 32]) -> Result<Self> {
        let rs = x25519_public(host_id).ok_or(LiteError::BadKey)?;
        let mut sym = Symmetric::new();
        sym.mix_hash(&rs);
        Ok(Initiator {
            sym,
            s: x25519_secret(device_seed),
            rs,
            e: ephemeral,
            device_id: ed25519_public(device_seed),
            max_record: MIN_RECORD,
        })
    }

    /// The first message (`-> e, es, s, ss` with the Hello), asking for
    /// `kind` and announcing `max_record`.
    pub fn hello(&mut self, kind: StreamKind, max_record: u16) -> Result<Vec<u8>> {
        self.hello_alpn(kind.alpn(), max_record)
    }

    /// Like [`Initiator::hello`], for a stream that is no [`StreamKind`]
    /// (the peer stream of two servers, `jonggrang/peer/1`): asks for the
    /// raw `alpn` (at most 255 bytes).
    pub fn hello_alpn(&mut self, alpn: &[u8], max_record: u16) -> Result<Vec<u8>> {
        let payload = Hello {
            device_id: self.device_id,
            max_record,
            alpn: alpn.to_vec(),
        }
        .encode()?;
        self.max_record = max_record;
        let mut out = Vec::with_capacity(HELLO_OVERHEAD + payload.len());
        let e_pub = x25519_base(&self.e);
        out.extend_from_slice(&e_pub);
        self.sym.mix_hash(&e_pub);
        self.sym.mix_key(dh(&self.e, &self.rs)?);
        let s_pub = x25519_base(&self.s);
        self.sym.encrypt_and_hash(&s_pub, &mut out)?;
        self.sym.mix_key(dh(&self.s, &self.rs)?);
        self.sym.encrypt_and_hash(&payload, &mut out)?;
        Ok(out)
    }

    /// Reads the host's message (`<- e, ee, se` with the Reply): the
    /// transport when accepted, [`LiteError::Refused`] when not.
    pub fn finish(mut self, msg: &[u8]) -> Result<Transport> {
        if msg.len() < REPLY_OVERHEAD {
            return Err(LiteError::Truncated);
        }
        let re = read_key(msg);
        self.sym.mix_hash(&re);
        self.sym.mix_key(dh(&self.e, &re)?);
        self.sym.mix_key(dh(&self.s, &re)?);
        let payload = self.sym.decrypt_and_hash(&msg[32..])?;
        let reply = Reply::decode(&payload)?;
        if reply.code != 0 {
            return Err(LiteError::Refused {
                code: reply.code,
                reason: reply.reason,
            });
        }
        let (send, recv) = self.sym.split();
        Ok(Transport {
            send,
            recv,
            send_max: reply.max_record as usize,
            recv_max: self.max_record as usize,
            hash: self.sym.h,
        })
    }
}

impl Drop for Initiator {
    fn drop(&mut self) {
        self.s.zeroize();
        self.e.zeroize();
    }
}

/// The host's side of the handshake.
pub struct Responder {
    sym: Symmetric,
    s: [u8; 32],
    e: [u8; 32],
    re: [u8; 32],
    rs: [u8; 32],
    peer_max: u16,
}

impl Responder {
    /// A handshake for the host with this ed25519 seed. `ephemeral`: 32
    /// fresh random bytes, never reused.
    pub fn new(host_seed: &[u8; 32], ephemeral: [u8; 32]) -> Self {
        let s = x25519_secret(host_seed);
        let mut sym = Symmetric::new();
        sym.mix_hash(&x25519_base(&s));
        Responder {
            sym,
            s,
            e: ephemeral,
            re: [0; 32],
            rs: [0; 32],
            peer_max: MIN_RECORD,
        }
    }

    /// Reads the device's first message. The Hello's device id is checked
    /// against the static key the handshake proved; look it up in the
    /// allowlist next and answer with [`Responder::reply`].
    pub fn read_hello(&mut self, msg: &[u8]) -> Result<Hello> {
        if msg.len() > MAX_MESSAGE {
            return Err(LiteError::TooLarge(msg.len()));
        }
        if msg.len() < HELLO_OVERHEAD {
            return Err(LiteError::Truncated);
        }
        self.re = read_key(msg);
        self.sym.mix_hash(&self.re);
        self.sym.mix_key(dh(&self.s, &self.re)?);
        let rs = self.sym.decrypt_and_hash(&msg[32..32 + 32 + TAG_LEN])?;
        self.rs = read_key(&rs);
        self.sym.mix_key(dh(&self.s, &self.rs)?);
        let payload = self.sym.decrypt_and_hash(&msg[32 + 32 + TAG_LEN..])?;
        let hello = Hello::decode(&payload)?;
        if x25519_public(&hello.device_id) != Some(self.rs) {
            return Err(LiteError::BadIdentity);
        }
        self.peer_max = hello.max_record;
        Ok(hello)
    }

    /// The second message (`<- e, ee, se` with `reply`), and the transport
    /// when `reply` accepts (`None` for a refusal: send the message, then
    /// close the connection).
    pub fn reply(mut self, reply: &Reply) -> Result<(Vec<u8>, Option<Transport>)> {
        let payload = reply.encode();
        if reply.code == 0 && reply.max_record < MIN_RECORD {
            return Err(LiteError::Malformed("reply (max record below 1024)"));
        }
        let mut out = Vec::with_capacity(REPLY_OVERHEAD + payload.len());
        let e_pub = x25519_base(&self.e);
        out.extend_from_slice(&e_pub);
        self.sym.mix_hash(&e_pub);
        self.sym.mix_key(dh(&self.e, &self.re)?);
        self.sym.mix_key(dh(&self.e, &self.rs)?);
        self.sym.encrypt_and_hash(&payload, &mut out)?;
        if out.len() > MAX_MESSAGE {
            return Err(LiteError::TooLarge(out.len()));
        }
        if reply.code != 0 {
            return Ok((out, None));
        }
        let (recv, send) = self.sym.split();
        let t = Transport {
            send,
            recv,
            send_max: self.peer_max as usize,
            recv_max: reply.max_record as usize,
            hash: self.sym.h,
        };
        Ok((out, Some(t)))
    }
}

impl Drop for Responder {
    fn drop(&mut self) {
        self.s.zeroize();
        self.e.zeroize();
    }
}

// --- transport ---

/// One decrypted transport message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Record<'a> {
    /// Stream bytes.
    Data(&'a [u8]),
    /// The sender closes the connection: a close code from
    /// [`crate::close`] and its reason. Last record.
    Close {
        /// The close code.
        code: u32,
        /// The reason.
        reason: &'a str,
    },
}

/// The encrypted channel after the handshake (the Noise transport phase).
pub struct Transport {
    send: CipherState,
    recv: CipherState,
    send_max: usize,
    recv_max: usize,
    hash: [u8; 32],
}

impl Transport {
    /// The handshake hash: the same on both sides, unique per connection.
    pub fn handshake_hash(&self) -> &[u8; 32] {
        &self.hash
    }

    /// The most stream bytes one record carries to the peer.
    pub fn max_data(&self) -> usize {
        self.send_max - TAG_LEN - 1
    }

    /// The largest transport message this side accepts (its receive buffer).
    pub fn max_receive(&self) -> usize {
        self.recv_max
    }

    fn seal_one(&mut self, kind: u8, head: &[u8], body: &[u8], out: &mut Vec<u8>) -> Result<()> {
        let len = 1 + head.len() + body.len() + TAG_LEN;
        if len > self.send_max {
            return Err(LiteError::TooLarge(len));
        }
        out.extend_from_slice(&(len as u16).to_be_bytes());
        let mut pt = Vec::with_capacity(len - TAG_LEN);
        pt.push(kind);
        pt.extend_from_slice(head);
        pt.extend_from_slice(body);
        self.send.encrypt(&[], &pt, out)
    }

    /// Appends `data` to `out` as length-prefixed records, split at
    /// [`Transport::max_data`].
    pub fn seal_data(&mut self, data: &[u8], out: &mut Vec<u8>) -> Result<()> {
        for chunk in data.chunks(self.max_data()) {
            self.seal_one(RECORD_DATA, &[], chunk, out)?;
        }
        Ok(())
    }

    /// Appends a length-prefixed close record to `out` (the reason is cut
    /// to fit one record).
    pub fn seal_close(&mut self, code: u32, reason: &str, out: &mut Vec<u8>) -> Result<()> {
        let mut end = reason.len().min(self.max_data() - 4);
        while !reason.is_char_boundary(end) {
            end -= 1;
        }
        self.seal_one(
            RECORD_CLOSE,
            &code.to_be_bytes(),
            &reason.as_bytes()[..end],
            out,
        )
    }

    /// Decrypts one transport message in place (without its length prefix:
    /// see [`take_message`]).
    pub fn open<'a>(&mut self, msg: &'a mut [u8]) -> Result<Record<'a>> {
        if msg.len() > self.recv_max {
            return Err(LiteError::TooLarge(msg.len()));
        }
        let n = self.recv.decrypt(&[], msg)?;
        let pt = &msg[..n];
        match pt.split_first() {
            Some((&RECORD_DATA, data)) => Ok(Record::Data(data)),
            Some((&RECORD_CLOSE, rest)) if rest.len() >= 4 => {
                let code = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]);
                let reason = core::str::from_utf8(&rest[4..])
                    .map_err(|_| LiteError::Malformed("close record"))?;
                Ok(Record::Close { code, reason })
            }
            _ => Err(LiteError::Malformed("record")),
        }
    }
}

/// Appends `[len u16 BE][msg]` to `out` (for the handshake messages; the
/// transport's `seal_*` add the prefix themselves).
pub fn frame_message(msg: &[u8], out: &mut Vec<u8>) -> Result<()> {
    let len = u16::try_from(msg.len()).map_err(|_| LiteError::TooLarge(msg.len()))?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(msg);
    Ok(())
}

/// Takes one length-prefixed message from the front of `buf`: `Some((start,
/// end))`, the message's range in `buf` (the next message starts at `end`),
/// once it is complete; `None` while more bytes are needed.
pub fn take_message(buf: &[u8]) -> Option<(usize, usize)> {
    let len = u16::from_be_bytes(*buf.first_chunk::<2>()?) as usize;
    (buf.len() >= 2 + len).then_some((2, 2 + len))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> [u8; 32] {
        let mut out = [0u8; 32];
        for (i, b) in out.iter_mut().enumerate() {
            *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap();
        }
        out
    }

    #[test]
    fn ed25519_public_matches_rfc8032() {
        // RFC 8032 section 7.1, test 1.
        let seed = hex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60");
        let want = hex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
        assert_eq!(ed25519_public(&seed), want);
        // The converted keys agree: x25519(secret) == to_montgomery(public).
        assert_eq!(
            Some(x25519_base(&x25519_secret(&seed))),
            x25519_public(&want)
        );
        assert_eq!(x25519_public(&[0u8; 32]), None, "low order");
    }

    #[test]
    fn hello_and_reply_round_trip() {
        let h = Hello {
            device_id: [7; 32],
            max_record: 4096,
            alpn: StreamKind::Operator.alpn().to_vec(),
        };
        let b = h.encode().unwrap();
        assert_eq!(b.len(), 36 + 20);
        assert_eq!(Hello::decode(&b).unwrap(), h);
        assert_eq!(h.kind(), Some(StreamKind::Operator));
        assert!(Hello::decode(&b[..40]).is_err());
        let r = Reply::refuse(1, "not paired");
        assert_eq!(Reply::decode(&r.encode()).unwrap(), r);
        assert!(Reply::decode(&[0, 0, 0, 0, 0, 1]).is_err(), "tiny max");
    }

    #[test]
    fn hello_with_a_raw_alpn() {
        let host = [3u8; 32];
        let dev = [5u8; 32];
        let mut init = Initiator::new(&dev, &ed25519_public(&host), [9; 32]).unwrap();
        let msg = init.hello_alpn(b"jonggrang/peer/1", 4096).unwrap();
        let mut resp = Responder::new(&host, [11; 32]);
        let h = resp.read_hello(&msg).unwrap();
        assert_eq!(h.alpn, b"jonggrang/peer/1");
        assert_eq!(h.kind(), None);
        assert_eq!(h.device_id, ed25519_public(&dev));
        assert!(init.hello_alpn(&[0u8; 256], 4096).is_err(), "alpn over 255");
    }

    #[test]
    fn framing() {
        let mut out = Vec::new();
        frame_message(b"abc", &mut out).unwrap();
        assert_eq!(out, [0, 3, b'a', b'b', b'c']);
        assert_eq!(take_message(&out), Some((2, 5)));
        assert_eq!(take_message(&out[..4]), None);
        assert_eq!(take_message(&out[..1]), None);
    }
}
