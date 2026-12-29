/* jonggrang C SDK: the default crypto backend on the vendored Monocypher
 * 4.0.2 (MIT for this file; Monocypher is CC0 or 2-clause BSD, see
 * monocypher/LICENCE.md). Leave this file out with -DJG_CRYPTO_CUSTOM. */
#ifndef JG_CRYPTO_CUSTOM

#include <string.h>

#include "jg_crypto.h"
#include "monocypher/monocypher-ed25519.h"
#include "monocypher/monocypher.h"

void jg_sha512(uint8_t out[64], const uint8_t *data, size_t len)
{
    crypto_sha512(out, data, len);
}

void jg_x25519(uint8_t out[32], const uint8_t sk[32], const uint8_t pk[32])
{
    crypto_x25519(out, sk, pk);
}

void jg_x25519_base(uint8_t out[32], const uint8_t sk[32])
{
    crypto_x25519_public_key(out, sk);
}

void jg_ed25519_base(uint8_t out[32], const uint8_t scalar[32])
{
    crypto_eddsa_scalarbase(out, scalar);
}

void jg_ed25519_to_x25519(uint8_t out[32], const uint8_t ed[32])
{
    crypto_eddsa_to_x25519(out, ed);
}

static void nonce12(uint8_t out[12], uint64_t n)
{
    int i;
    memset(out, 0, 4);
    for (i = 0; i < 8; i++) {
        out[4 + i] = (uint8_t)(n >> (8 * i));
    }
}

void jg_aead_seal(const uint8_t key[32], uint64_t n, const uint8_t *ad, size_t ad_len,
                  uint8_t *buf, size_t len, uint8_t tag[16])
{
    crypto_aead_ctx ctx;
    uint8_t nonce[12];
    nonce12(nonce, n);
    crypto_aead_init_ietf(&ctx, key, nonce);
    crypto_aead_write(&ctx, buf, tag, ad, ad_len, buf, len);
    crypto_wipe(&ctx, sizeof ctx);
}

int jg_aead_open(const uint8_t key[32], uint64_t n, const uint8_t *ad, size_t ad_len,
                 uint8_t *buf, size_t len, const uint8_t tag[16])
{
    crypto_aead_ctx ctx;
    uint8_t nonce[12];
    int r;
    nonce12(nonce, n);
    crypto_aead_init_ietf(&ctx, key, nonce);
    r = crypto_aead_read(&ctx, buf, tag, ad, ad_len, buf, len);
    crypto_wipe(&ctx, sizeof ctx);
    return r == 0 ? 0 : -1;
}

void jg_wipe(void *p, size_t len)
{
    crypto_wipe(p, len);
}

#endif
