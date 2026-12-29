/* jonggrang C SDK: the crypto interface (MIT).
 *
 * Every primitive the lite handshake needs, behind plain functions. The
 * default backend (jg_crypto.c) uses the vendored Monocypher for X25519,
 * ChaCha20-Poly1305, SHA-512 and the Edwards base point, and jg_sha256.c
 * for SHA-256. To use another library (ESP-IDF's mbedTLS, a hardware
 * accelerator), build with -DJG_CRYPTO_CUSTOM, leave out jg_crypto.c and
 * jg_sha256.c, and implement every function below. */
#ifndef JG_CRYPTO_H
#define JG_CRYPTO_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct {
    uint32_t state[8];
    uint64_t count;      /* bytes hashed so far */
    uint8_t block[64];
    size_t used;         /* bytes in block */
} jg_sha256_ctx;

void jg_sha256_init(jg_sha256_ctx *ctx);
void jg_sha256_update(jg_sha256_ctx *ctx, const void *data, size_t len);
void jg_sha256_final(jg_sha256_ctx *ctx, uint8_t out[32]);

/* SHA-512 of one buffer. */
void jg_sha512(uint8_t out[64], const uint8_t *data, size_t len);

/* X25519: out = clamp(sk) * pk; out = clamp(sk) * 9. */
void jg_x25519(uint8_t out[32], const uint8_t sk[32], const uint8_t pk[32]);
void jg_x25519_base(uint8_t out[32], const uint8_t sk[32]);

/* The compressed Edwards point [scalar]B (scalar already clamped). */
void jg_ed25519_base(uint8_t out[32], const uint8_t scalar[32]);
/* An ed25519 public key in Montgomery form: u = (1 + y) / (1 - y). */
void jg_ed25519_to_x25519(uint8_t out[32], const uint8_t ed[32]);

/* ChaCha20-Poly1305 (RFC 8439) with the Noise nonce: 4 zero bytes, then
 * n as 8 bytes little-endian. In place: buf holds the plaintext, then the
 * ciphertext. open returns 0 when the tag checks, -1 otherwise (buf is
 * left unchanged then). */
void jg_aead_seal(const uint8_t key[32], uint64_t n, const uint8_t *ad, size_t ad_len,
                  uint8_t *buf, size_t len, uint8_t tag[16]);
int jg_aead_open(const uint8_t key[32], uint64_t n, const uint8_t *ad, size_t ad_len,
                 uint8_t *buf, size_t len, const uint8_t tag[16]);

/* Overwrites secrets in a way the compiler keeps. */
void jg_wipe(void *p, size_t len);

#ifdef __cplusplus
}
#endif

#endif
