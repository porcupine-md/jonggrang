---
id: 01MB0K173FCV7TTCRRSBZN0EH6
kind: fact
title: 'sdk e2e drives TS/Python via e2e/sdk_ts_client.mjs and e2e/sdk_py_client.py (SDK_DIR store, error <Kind>: msg, exit 1)'
about:
- e2e/38-sdk.yaml
- sdk/ts/**
- sdk/python/**
- sdk/esp32-iroh/**
links: []
supersedes: []
by:
  agent: a60
  task: sdk-family-e2e-5
  branch: master
created: 2026-12-29T09:45:18Z
---

TS imports sdk/ts/dist (the scenario runs npm ci && npm run build when missing); Python imports sdk/python/src with the system python3 (needs cryptography). The ESP32 path builds sdk/esp32-iroh with cargo +stable --target <host triple> and runs it with JG_TICKET/JG_PAIR_CODE/JG_ESP32_STORE; on revoke it logs 'session ended: …revoked' and keeps retrying.
