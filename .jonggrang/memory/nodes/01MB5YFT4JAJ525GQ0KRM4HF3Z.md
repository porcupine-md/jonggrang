---
id: 01MB5YFT4JAJ525GQ0KRM4HF3Z
kind: fact
title: 'Local Android SDK builds: NDK r28c at ~/Android/android-ndk-r28c, cargo-ndk installed; use a scratch CARGO_TARGET_DIR'
about:
- crates/jonggrang-sdk/**
- .github/workflows/ci.yml
links: []
supersedes: []
by:
  agent: a88
  task: sdk-mobile-ci
  branch: master
created: 2026-12-31T11:41:42Z
---

ANDROID_NDK_HOME=$HOME/Android/android-ndk-r28c CARGO_TARGET_DIR=<scratch> cargo ndk -t arm64-v8a -t x86_64 -P 24 build -p jonggrang-sdk --no-default-features --features mobile. iOS cannot be built on Linux (ring/blake3 need the iOS SDK).
