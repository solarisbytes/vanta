# Architecture Decision Records

This directory captures non-obvious architectural and platform decisions in Vanta.
Comments in source code should not be the only place a decision is recorded: if a
comment explains _why_ a non-obvious choice was made, move that rationale here and
leave the code self-explanatory.

## Index

- [0001 — Raw profiles stay immutable](0001-raw-profile-immutability.md)
- [0002 — Geo database bootstrap order](0002-geodata-bootstrap-order.md)
- [0003 — macOS TUN runs a root-owned core copy](0003-macos-tun-root-owned-core.md)
- [0004 — macOS tray menu lifecycle and generations](0004-macos-tray-menu-lifecycle.md)
- [0005 — macOS WKWebView click-order workaround](0005-macos-wkwebview-click-order-fix.md)
- [0006 — Controller CORS placeholder origin](0006-controller-cors-placeholder-origin.md)
- [0007 — Graceful shutdown sequence](0007-graceful-shutdown-sequence.md)
- [0008 — Localization boundaries](0008-localization-boundaries.md)
- [0009 — Policy legacy compatibility](0009-policy-legacy-compatibility.md)
- [0010 — Core and app update verification](0010-core-and-app-update-verification.md)
- [0011 — Atomic persistence and recovery](0011-atomic-persistence-and-recovery.md)
- [0012 — Diagnostics route expansion ownership](0012-diagnostics-route-expansion-ownership.md)
- [0013 — 远程规则包而非远程策略包](0013-remote-rule-packs.md)
- [0014 — CLI proxy sync ownership and network sensor boundaries](0014-cli-proxy-sync-ownership.md)

## Adding an ADR

1. Copy the format below into the next numbered file.
2. Link it from the index and, when it changes an invariant, from `AGENTS.md`.
3. Keep it short: context, decision, consequences, and the code paths it constrains.
4. Remove the corresponding narrative comment from the code once the ADR exists.

```md
# NNNN — Title

- Status: Accepted
- Supersedes: —

## Context

What forced a decision.

## Decision

What we do and why.

## Consequences

What becomes easier or harder, and which code paths must follow this rule.
```
