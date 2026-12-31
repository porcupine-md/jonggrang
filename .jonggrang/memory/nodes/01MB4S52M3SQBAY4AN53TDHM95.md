---
id: 01MB4S52M3SQBAY4AN53TDHM95
kind: convention
title: Centered list popups in the candi client are ContextMenu targets with their own renderer (Sessions, Activity)
about:
- candi/src/client/shell/**
links: []
supersedes: []
by:
  agent: a72
  task: t20-2
  branch: master
created: 2026-12-31T00:49:13Z
---

Add a ClientContextMenuTarget variant, list it in ClientContextMenuOverlay::centered(), give it items in target_items(), dispatch activation in activate_context_menu_item, a route_<x>_key in overlay_input's ContextMenu branch, and an early return in overlays::render_context_menu for a titled renderer. Server data comes via push_endpoint_method_with_kind + a PendingEndpointKind handled early in actions.rs (also add it to the exhaustive match in worktrees.rs). Periodic refresh: hook tick_jonggrang.
