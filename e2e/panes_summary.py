#!/usr/bin/env python3
"""pane_list's JSON (stdin) as one line per pane, for regex checks in
e2e/50-native-client-api.yaml:

  <id> tab=<tab> kind=<kind> state=<program_status.state>
       source=<program_status.source> app=<app|-> unseen=<true|false>

Input that is not pane_list JSON is printed as is (an error line)."""
import json
import sys

raw = sys.stdin.read()
try:
    panes = json.loads(raw)["panes"]
except (ValueError, KeyError, TypeError):
    print(raw, end="")
    sys.exit(1)
for p in panes:
    ps = p.get("program_status") or {}
    print(
        "%s tab=%s kind=%s state=%s source=%s app=%s unseen=%s"
        % (
            p.get("id"),
            p.get("tab"),
            p.get("kind"),
            ps.get("state", "-"),
            ps.get("source", "-"),
            ps.get("app") or "-",
            str(p.get("unseen")).lower(),
        )
    )
