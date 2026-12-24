---
id: 01MAKA52KJNFFQ2GSDH82EKE62
kind: gotcha
title: macOS `security import` cannot read OpenSSL 3 PKCS#12; release.yml re-wraps it as legacy first
about:
- .github/workflows/release.yml
- docs/release.md
links: []
supersedes: []
by:
  agent: a11
  task: release-fix-signing
  branch: master
created: 2026-12-24T05:59:59Z
---

OpenSSL 3 writes AES-256/PBES2 .p12 by default, and macOS `security` fails with 'Unable to decode the provided data'. release.yml decodes the secret, re-exports it with openssl@3 -legacy (or LibreSSL /usr/bin/openssl, which has no -legacy flag and writes legacy by default) and then imports it. Keep the -legacy flag on the OpenSSL 3 read steps too: Keychain Access exports use RC2/3DES, which OpenSSL 3 only reads with -legacy.
