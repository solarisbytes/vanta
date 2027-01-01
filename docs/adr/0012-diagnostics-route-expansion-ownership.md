# 0012 — Diagnostics route expansion ownership

- Status: Accepted

## Context

Target diagnostics need the effective policy route to know which leaf outbound
can be probed. Policy-chain expansion logic already exists on the frontend
(`src/lib/proxyGroupGraph.ts::resolveEffectiveRoute`). Duplicating it in Rust
would create two implementations that drift.

## Decision

Policy-chain expansion lives only on the frontend. The backend accepts the
resolved route, performs DNS/rule matching and native Mihomo
`/proxies/:name/delay?url=` probing, and does not expand policy groups. Egress IP
discovery is a separate stage always routed through the local Mihomo mixed port;
ASN enrichment reads the local `ASN.mmdb` with zero third-party lookups.

## Consequences

- Backend diagnostics must not start expanding policy groups again.
- Frontend rule-type normalization has a single owner (`normalizeRuleType` in
  `src/lib/ruleRuntime.ts`, reused by `ruleMatching.ts`); its canonical vectors are
  mirrored by Rust tests in `rule_verify.rs` to catch cross-language drift.
- A target with no probeable leaf (e.g. `REJECT`) is reported without probing.

## References

- `src-tauri/src/core/diagnostics.rs`
- `src/lib/proxyGroupGraph.ts`
- `src/components/diagnostics/TargetDiagnosticsDrawer.tsx`
