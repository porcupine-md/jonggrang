//! The pure-Rust TLS crypto provider (feature `tls-rustcrypto`): no ring,
//! no C compiler, so the iroh transport builds for ESP32 (ESP-IDF std),
//! RISC-V and other targets ring does not support.
//!
//! rustls-rustcrypto supplies TLS 1.3 (and 1.2) cipher suites, key
//! exchange and signature verification, but no QUIC packet protection
//! (`quic: None`), which iroh's QUIC needs. This module adds it for
//! TLS13_AES_128_GCM_SHA256, the suite every QUIC handshake must offer
//! (RFC 9001, 5.3), keeping the provider's other suites for the TLS to the
//! relays. Adapted from n0's iroh-esp32-examples (MIT OR Apache-2.0).

use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockEncrypt, KeyInit as _};
use aes_gcm::aead::AeadInPlace as _;
use rustls::crypto::cipher::{AeadKey, Iv, Nonce};
use rustls::crypto::{CipherSuiteCommon, CryptoProvider};
use rustls::{quic, CipherSuite, SupportedCipherSuite, Tls13CipherSuite};

/// rustls-rustcrypto with QUIC support on AES-128-GCM (first, as the
/// initial QUIC suite); its other suites and key exchange groups stay.
pub fn provider() -> CryptoProvider {
    let base = rustls_rustcrypto::provider();
    let mut cipher_suites = vec![SupportedCipherSuite::Tls13(QUIC_AES_128_GCM)];
    cipher_suites.extend(
        base.cipher_suites
            .iter()
            .copied()
            .filter(|s| s.suite() != CipherSuite::TLS13_AES_128_GCM_SHA256),
    );
    CryptoProvider {
        cipher_suites,
        ..base
    }
}

static QUIC_AES_128_GCM: &Tls13CipherSuite = match &rustls_rustcrypto::TLS13_AES_128_GCM_SHA256 {
    SupportedCipherSuite::Tls13(inner) => &Tls13CipherSuite {
        common: CipherSuiteCommon {
            suite: inner.common.suite,
            hash_provider: inner.common.hash_provider,
            confidentiality_limit: inner.common.confidentiality_limit,
        },
        hkdf_provider: inner.hkdf_provider,
        aead_alg: inner.aead_alg,
        quic: Some(&Aes128GcmQuic),
    },
    #[allow(unreachable_patterns)]
    _ => panic!("TLS13_AES_128_GCM_SHA256 is a TLS 1.3 suite"),
};

struct Aes128GcmQuic;

impl quic::Algorithm for Aes128GcmQuic {
    fn packet_key(&self, key: AeadKey, iv: Iv) -> Box<dyn quic::PacketKey> {
        let key = aes_gcm::Aes128Gcm::new_from_slice(key.as_ref()).expect("a 16-byte key");
        Box::new(PacketKey { iv, key })
    }

    fn header_protection_key(&self, key: AeadKey) -> Box<dyn quic::HeaderProtectionKey> {
        let cipher = aes::Aes128::new(GenericArray::from_slice(key.as_ref()));
        Box::new(HeaderKey(cipher))
    }

    fn aead_key_len(&self) -> usize {
        16
    }
}

/// QUIC header protection: AES-ECB of the sample (RFC 9001, 5.4.3).
struct HeaderKey(aes::Aes128);

impl HeaderKey {
    fn mask(&self, sample: &[u8]) -> Result<[u8; 5], rustls::Error> {
        if sample.len() != 16 {
            return Err(rustls::Error::General("QUIC header sample length".into()));
        }
        let mut block = GenericArray::clone_from_slice(sample);
        self.0.encrypt_block(&mut block);
        let mut mask = [0u8; 5];
        mask.copy_from_slice(&block[..5]);
        Ok(mask)
    }
}

impl quic::HeaderProtectionKey for HeaderKey {
    fn encrypt_in_place(
        &self,
        sample: &[u8],
        first: &mut u8,
        packet_number: &mut [u8],
    ) -> Result<(), rustls::Error> {
        let mask = self.mask(sample)?;
        apply_header_mask(&mask, first, packet_number, false);
        Ok(())
    }

    fn decrypt_in_place(
        &self,
        sample: &[u8],
        first: &mut u8,
        packet_number: &mut [u8],
    ) -> Result<(), rustls::Error> {
        let mask = self.mask(sample)?;
        apply_header_mask(&mask, first, packet_number, true);
        Ok(())
    }

    fn sample_len(&self) -> usize {
        16
    }
}

/// QUIC packet protection with AES-128-GCM (RFC 9001, 5.3).
struct PacketKey {
    iv: Iv,
    key: aes_gcm::Aes128Gcm,
}

impl PacketKey {
    fn seal(
        &self,
        nonce: Nonce,
        aad: &[u8],
        payload: &mut [u8],
    ) -> Result<quic::Tag, rustls::Error> {
        let tag = self
            .key
            .encrypt_in_place_detached(aes_gcm::Nonce::from_slice(&nonce.0), aad, payload)
            .map_err(|_| rustls::Error::EncryptError)?;
        Ok(quic::Tag::from(tag.as_ref()))
    }

    fn open<'a>(
        &self,
        nonce: Nonce,
        aad: &[u8],
        payload: &'a mut [u8],
    ) -> Result<&'a [u8], rustls::Error> {
        let len = payload
            .len()
            .checked_sub(16)
            .ok_or(rustls::Error::DecryptError)?;
        let (msg, tag) = payload.split_at_mut(len);
        self.key
            .decrypt_in_place_detached(
                aes_gcm::Nonce::from_slice(&nonce.0),
                aad,
                msg,
                aes_gcm::Tag::from_slice(tag),
            )
            .map_err(|_| rustls::Error::DecryptError)?;
        Ok(&payload[..len])
    }
}

impl quic::PacketKey for PacketKey {
    fn encrypt_in_place(
        &self,
        packet_number: u64,
        aad: &[u8],
        payload: &mut [u8],
    ) -> Result<quic::Tag, rustls::Error> {
        self.seal(Nonce::new(&self.iv, packet_number), aad, payload)
    }

    fn encrypt_in_place_for_path(
        &self,
        path_id: u32,
        packet_number: u64,
        aad: &[u8],
        payload: &mut [u8],
    ) -> Result<quic::Tag, rustls::Error> {
        self.seal(
            Nonce::for_path(path_id, &self.iv, packet_number),
            aad,
            payload,
        )
    }

    fn decrypt_in_place<'a>(
        &self,
        packet_number: u64,
        aad: &[u8],
        payload: &'a mut [u8],
    ) -> Result<&'a [u8], rustls::Error> {
        self.open(Nonce::new(&self.iv, packet_number), aad, payload)
    }

    fn decrypt_in_place_for_path<'a>(
        &self,
        path_id: u32,
        packet_number: u64,
        aad: &[u8],
        payload: &'a mut [u8],
    ) -> Result<&'a [u8], rustls::Error> {
        self.open(
            Nonce::for_path(path_id, &self.iv, packet_number),
            aad,
            payload,
        )
    }

    fn tag_len(&self) -> usize {
        16
    }

    fn integrity_limit(&self) -> u64 {
        1 << 52 // RFC 9001, 6.6
    }

    fn confidentiality_limit(&self) -> u64 {
        1 << 23 // RFC 9001, 6.6
    }
}

/// Header protection (RFC 9001, 5.4.1): mask the low bits of the first
/// byte and only the packet number's own bytes. `masked`: the first byte
/// is masked now (decrypting), so unmask it to read the number's length.
fn apply_header_mask(mask: &[u8; 5], first: &mut u8, packet_number: &mut [u8], masked: bool) {
    let bits = if *first & 0x80 == 0x80 { 0x0f } else { 0x1f };
    let plain = if masked {
        *first ^ (mask[0] & bits)
    } else {
        *first
    };
    let pn_len = (plain & 0x03) as usize + 1;
    *first ^= mask[0] & bits;
    for (b, m) in packet_number.iter_mut().zip(&mask[1..]).take(pn_len) {
        *b ^= m;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::quic::{HeaderProtectionKey as _, PacketKey as _};

    fn hex(s: &str) -> Vec<u8> {
        data_encoding::HEXLOWER.decode(s.as_bytes()).unwrap()
    }

    /// RFC 9001, A.2: header protection of the client Initial packet.
    #[test]
    fn rfc9001_client_initial_header_protection() {
        let hp = hex("9f50449e04a0e810283a1e9933adedd2");
        let cipher = aes::Aes128::new(GenericArray::from_slice(&hp));
        let key = HeaderKey(cipher);
        let sample = hex("d1b1c98dd7689fb8ec11d242b123dc9b");
        let mask = key.mask(&sample).unwrap();
        assert_eq!(mask.to_vec(), hex("437b9aec36"));
        let mut first = 0xc3u8;
        let mut pn = [0x00, 0x00, 0x00, 0x02];
        key.encrypt_in_place(&sample, &mut first, &mut pn).unwrap();
        assert_eq!(first, 0xc0);
        assert_eq!(pn.to_vec(), hex("7b9aec34"));
        key.decrypt_in_place(&sample, &mut first, &mut pn).unwrap();
        assert_eq!((first, pn), (0xc3, [0, 0, 0, 2]));
    }

    #[test]
    fn packet_key_round_trips() {
        let key = PacketKey {
            iv: Iv::new([7u8; 12]),
            key: aes_gcm::Aes128Gcm::new_from_slice(&[9u8; 16]).unwrap(),
        };
        let mut buf = b"hello quic".to_vec();
        let tag = key.encrypt_in_place(5, b"hdr", &mut buf).unwrap();
        buf.extend_from_slice(tag.as_ref());
        assert_eq!(
            key.decrypt_in_place(5, b"hdr", &mut buf).unwrap(),
            b"hello quic"
        );
        let mut bad = buf.clone();
        assert!(key.decrypt_in_place(6, b"hdr", &mut bad).is_err());
    }

    #[test]
    fn provider_offers_quic_on_aes_128_gcm() {
        let p = provider();
        let first = p.cipher_suites[0];
        assert_eq!(first.suite(), CipherSuite::TLS13_AES_128_GCM_SHA256);
        assert!(first.tls13().unwrap().quic.is_some());
    }
}
