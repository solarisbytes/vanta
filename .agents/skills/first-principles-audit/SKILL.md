---
name: first-principles-audit
description: Adversarial, falsification-first system audit for features, commits, PRs, or roadmap phases — verifies requirement traceability, invariants, rollback/recovery paths, trust boundaries, cross-platform runtime assumptions, and counterexample tests. Use when asked for 第一性原理审计 / 深度审计 / 系统不变量审计 / 发布前系统排查 / first-principles, design, invariant, or failure-mode audit, especially after ordinary diff code review. Skip for pure docs, copy/i18n tweaks, formatting, or obvious single-line fixes.
---

# First-Principles System Audit

This is not a second pass of diff code review. The objective is to answer one question:

> **Under the original requirements, architectural invariants, and real runtime environments, does this system still hold across every critical and failure path?**

Adopt a **falsification-first** posture: treat comments, naming, and passing happy-path tests as claims to test, not proof. Trust only traceable data flows, state transitions, and failure branches.

## Execution Mode & Boundaries

- **Context isolation**: When auditing work implemented in the current session, dispatch a **read-only, fresh-context subagent** with only the diff/file scope, requirement sources, and invariant references — strip the implementer's rationale and conclusions. When running in a fresh session directly, execute inline. If isolation is unavailable (e.g. nested subagent), proceed inline and label the report as a **same-context degraded self-audit**.
- **Read-only by default**: Do not edit workspace files during the audit phase; deliver the report and wait for confirmation before fixing. If the user explicitly asks to audit and fix in one pass, still emit the concise audit report before modifying code. Read-only inspection commands (`git show`, `git diff`, test listing, config inspection) are encouraged to verify claims against real code.
- **When NOT to use**: Pure documentation, copy/i18n tweaks, formatting, mechanical renames, or obvious single-line fixes.

## Audit Procedure

### 1. Define Scope, Requirement Sources & Slicing

Record before reading details:

1. **Audit target**: Commit/PR/branch (`git show --stat <ref>`), changed files, and cross-layer call chains (Rust / TS / Tauri config / locales / CI).
2. **Requirement sources** (in strict priority order — never reverse-engineer requirements from the implementation):
   1. Issue/PR description, user prompt, or task acceptance criteria
   2. Architectural invariants (`AGENTS.md`, `.agents/rules/*`, `docs/adr/*`) and public contracts
   3. Design or roadmap documents when the workspace provides them
      If implementation conflicts with a higher-priority source, record it as a finding.
3. **Runtime matrix**: macOS / Linux / Windows, real WebView CSP, with vs without sidecar binary, privileged daemon vs unprivileged user, plain-browser `vite dev`, offline/restart/background states.
4. **Slicing rule**: For large scopes (e.g. ≥3 subsystems or a full roadmap phase), decompose by subsystem or trust boundary — optionally fanning out read-only subagents per slice — then run a final cross-slice pass on shared contracts.
5. **Project invariants**: When auditing Vanta, load [`references/vanta-invariants.md`](references/vanta-invariants.md) alongside `AGENTS.md` and `.agents/rules/*`.

### 2. Reconstruct the Minimal System Model

Before line-by-line review, map the change along four axes (keep concise and relevant to the target):

- **Data flow & source of truth**: input → parse/validate → persist → synthesize/execute → display.
- **State machine & lifecycle**: start/stop, reload, rollback, install/update, background scheduler, user cancel, crash/exit.
- **Trust & process boundaries**: external input / WebView / host / sidecar / privileged service / remote storage / Keychain / logs & errors.
- **Resource & platform assumptions**: cardinality, polling cadence, memory/decompression bounds, compile-time `cfg` vs runtime probes.

### 3. Falsify Across Six Lenses & Trace Requirements

Probe every modified path and its callers through six non-overlapping lenses:

1. **State Machine, Rollback & Concurrency**
   - Multi-step operations: atomicity, partial-success rollback across files, process, memory, and UI state; fallbacks must never tear down a healthy prior instance without guaranteed recovery.
   - Concurrency & lifecycle: lock ordering and re-entrancy, holding sync locks across `.await`, async cancellation safety, background scheduler races, duplicate triggers, crash/exit cleanup, and orphan child processes.
2. **Requirement Semantics & Fail-Closed Behavior**
   - Ignored return values (especially `bool` validation results, `let _ =`, silent `Err` drops) and silent degradation to syntax-only checks or defaults.
   - Extreme and adversarial inputs: empty, missing/unknown critical fields, malformed syntax, duplicates, aliases, oversized or high-cardinality payloads.
   - Fail-closed enforcement on security/integrity paths; user-visible persisted errors and alerts rather than stderr-only logging.
3. **Trust Boundaries, Security & Cross-Process Faults**
   - Least data across IPC/process/storage boundaries; redaction of credentials, tokens, passphrases, and sensitive URLs in logs, errors, previews, and diagnostics; secret zeroization and lifecycle cleanup.
   - Filesystem & privilege boundaries: symlinks, TOCTOU, path traversal, atomic replace and temp cleanup; privileged services must load only root-owned verified binaries, check peer credentials/permissions, and quote arguments safely; minimal Tauri capabilities and real runtime CSP (`data:` / `blob:` / `ipc:`).
   - Cross-process fault handling: disconnect, partial response, timeout, version skew, and reconnect storms between WebView, host, sidecar, and daemon.
4. **Data Plane, Protocol & Persistence Contracts**
   - Domain and protocol semantics: routing/rule precedence and shadowing, CIDR/IP/domain edge cases, DNS/Fake-IP leaks, fallback loops, and sidecar schema compatibility.
   - Backward-compatible persistence (`#[serde(default)]`, legacy deserialization, backup exclusions), stable non-localized storage keys (localize only at display boundaries), timezone/midnight resets, and complete cross-layer propagation for new settings.
5. **Resource Bounds & Cross-Platform Runtime**
   - Uniform caps on every tracked dimension/key, queue, buffer, decompression ratio, temp file, and spawned process; hot-path efficiency (avoiding per-tick connection opens, N+1 queries, or O(n²) scans).
   - Runtime capability probing vs compile-time `cfg!`; honest capability flags and actionable errors when OS tools/devices are absent; path separators, permissions, Windows rename semantics, and platform-scoped dependencies.
6. **UI Edge States & Counterexample Tests**
   - Empty/partial/error states, plain-browser `vite dev` fallback, denied permissions, async response races, stale modal state, retryability, and non-duplicate notifications.
   - Test fidelity: verify requirements under failure injection (missing binary, validation returning `false`, reload/start failure, denied permissions, malformed input, user cancel, missing OS capability) rather than mirroring happy-path code or hiding real WebView/OS behavior behind jsdom mocks.

**Requirement Traceability Matrix (required)**: Map each acceptance criterion or contract item to its implementation, happy path, failure/edge path, test location, and status (`PASS` | `PARTIAL` | `GAP` | `UNVERIFIED`). Any requirement lacking failure-path verification cannot be marked `PASS`. For scopes exceeding 15 rows, report summary counts and expand all non-`PASS` rows in full.

### 4. Self-Falsify Every Finding (Anti-Noise Gate)

Before emitting a finding, attempt to disprove it:

- Read full surrounding callers, callees, and upstream guards — never conclude from diff hunks alone.
- Construct a concrete, reachable trigger path (`real entrypoint + input/state → file:line → violated invariant`).
- If reachability cannot be verified statically, either move it to **Audit Blind Spots** as `UNVERIFIED` or drop it. Never inflate speculative concerns into High or Critical.

## Severity Rubric & Release Gate

- **Critical**: Security/trust-boundary breach, data loss/corruption, or unrecoverable crash/lockout. **Blocks completion/release.**
- **High**: Violated requirement or architectural invariant, broken rollback/recovery, or silent failure on a critical path. **Fix and re-audit required.**
- **Medium**: Edge-case or cross-platform degradation, resource/performance risk under load, or missing failure-path counterexample test. **Fix or record an explicit user-accepted trade-off.**
- **Low**: Minor contract inconsistency or observability gap. **Optional follow-up.**

## Report Structure

Use this exact structure (skip style nitpicks):

1. **Verdict & Risk Summary** — Overall status, audit mode (`Fresh-context` vs `Same-context degraded`), and top risks.
2. **Requirement Traceability Matrix** — Columns: `Requirement | Implementation | Happy Path | Failure/Edge Path | Test | Status`.
3. **Findings** (sorted Critical → Low) — For each finding include:
   - **Severity & Category** (`Invariant Violation` | `Requirement Gap` | `Security` | `Data Loss` | `Cross-Platform` | `Test Gap` | `Contract Drift`)
   - **Evidence**: `path/to/file:line` and relevant call chain
   - **Failure Scenario**: concrete input/state and actual system behavior
   - **Impact**: user, security, data, or availability consequence
   - **Fix Direction**: minimal correct fix + required counterexample test
4. **Verified Invariants** — Coverage proof listing the invariants and failure paths confirmed intact, with file/test evidence (facts only, no generic praise).
5. **Audit Blind Spots & Static Assumptions** — Platform branches, missing binaries/credentials, or runtime conditions checked only statically.
6. **Recommended Fix Order & Verification Commands**

If zero findings emerge, still populate sections 1, 2, 4, and 5 thoroughly — never output a bare "LGTM".

## Pairing with Code Review & Re-Audit

- **Diff Code Review** owns local logic, readability, formatting, and localized bugs. **First-Principles Audit** owns system models, requirement fidelity, failure/rollback paths, trust boundaries, resource limits, cross-platform runtime assumptions, and counterexample tests. Run both before declaring significant work complete.
- After fixes land, run a **targeted re-audit** over only the modified files, previously non-`PASS` matrix rows, and newly introduced failure paths. Cap automated fix/re-audit loops at 2–3 cycles; escalate unresolved issues to the user.
