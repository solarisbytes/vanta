---
name: develop-feature
description: End-to-end requirement development workflow for Vanta — turn a feature request or roadmap item into an acceptance-checked task list, delegate implementation to fresh-context subagents, audit the result with first-principles-audit, delegate fixes, run code-simplifier, verify the gate, and commit. Use when asked to develop a feature, implement a requirement, split a requirement into tasks, implement a roadmap item, or build a feature end-to-end.
---

# Develop Feature (Requirement → Ship)

The main agent is the **orchestrator and final owner**; it does not silently write the bulk of the implementation itself. Subagents do isolated implementation and fix work, the main agent owns requirements, task decomposition, audit verdict, integration, verification, and the commit.

```
Requirement
  → Phase 0  Clarify + acceptance criteria + task list        (main agent)
  → Phase 1  Implement tasks in fresh-context subagents       (subagents)
  → Phase 2  first-principles-audit on the integrated diff    (main agent + read-only auditor)
  → Phase 3  Fix findings in fresh-context subagents          (subagents)
  → Phase 4  code-simplifier on touched code                  (subagent or main agent)
  → Phase 5  Verification gate + commit                       (main agent)
```

## Execution Rules

- **Never commit inside a subagent.** Only Phase 5 commits, after the gate passes.
- **Fresh context per dispatch**: give each subagent only the task spec, relevant file paths, invariant/rule paths, and acceptance criteria — not your private reasoning or prior conclusions. For the audit, this isolation is mandatory.
- **Subagent output contract**: every dispatch must return (1) changed files, (2) tests added/updated, (3) commands run with pass/fail, (4) deviations from the task spec, (5) unresolved questions. Reject and re-dispatch a task whose report is incomplete.
- **How to dispatch**: use the `subagent` tool (vendored at `.pi/extensions/subagent/`; isolated child process per invocation) with `agentScope: "both"` and these roles from `.pi/agents/`: `worker` for Phase 1 implementation and Phase 3 fixes, `auditor` (read-only) for Phase 2 and targeted re-audits, `simplifier` for Phase 4. The tool supports single (`agent` + `task`), parallel (`tasks`), and chain (`chain`) modes. Child processes run with `PI_SUBAGENT=1`; the extension blocks git-mutating bash commands (`add`, `commit`, `push`, `reset`, `checkout`, etc.) so subagents cannot stage or commit. If the tool is unavailable, write the full task prompt to a temporary file and run an isolated `pi --print --no-session --tools read,bash,edit,write "$(cat <task-file>)"` subprocess from the repository root (or the equivalent CLI for the active runtime). Check the subprocess exit code and validate its report against the output contract before accepting it; a non-zero exit or incomplete report is a failed task. If neither path is possible, do the work inline and label the run as **same-context degraded** in the final report.
- **New work goes back to the task list**: if a subagent or the main agent discovers missing scope or a hidden defect during implementation, record it as a new task (updating acceptance criteria if needed) before dispatching it. Never let a subagent expand scope inside an existing task.
- **Skip rule**: for an obvious single-line fix, docs/i18n-only tweak, or formatting-only change, skip Phase 0 task splitting and subagent delegation; still run the applicable verification gate. Never skip Phase 5.

## Phase 0 — Clarify, Acceptance Criteria, Task List

Do this yourself before dispatching anything.

1. **Record the workspace baseline**: capture `git status --porcelain` and note pre-existing dirty files before any work starts. If any file in the planned scope already has uncommitted changes, stop and ask the user how to proceed; never overwrite or revert existing work.
2. **Restate the requirement** in one paragraph and list testable acceptance criteria (each must be assertable by a test or a concrete command). Add explicit **Non-Goals** and the platform matrix that applies (macOS / Linux / Windows, TUN on/off, sidecar present/absent, plain-browser `vite dev`, offline/restart).
3. **Load project context**: `AGENTS.md`, `.agents/rules/frontend-ui.md` and/or `.agents/rules/rust-tauri.md`, and the relevant `docs/feature-roadmap-design.md` / existing ADRs. List which architectural invariants the change touches and which existing ADRs it must respect or supersede.
4. **Gate**: if requirements are ambiguous, conflicting, or force a non-obvious architecture/data-contract tradeoff, stop and ask the user. If a cross-cutting decision is non-obvious, add an ADR task per `docs/adr/README.md` (and link it from `AGENTS.md` if it changes an invariant).
5. **Split into ordered tasks.** Each task must be executable by a subagent with no conversation history. Write the list (in your response/plan) with this shape:

```md
### Task N — <title>

- Scope: <files/directories the subagent may edit>
- Depends on: <task ids or none>
- Spec: <exact behavior/contract, types, edge cases>
- Invariants / rules: <AGENTS.md bullets + .agents/rules/*.md + ADR ids>
- Acceptance: <criteria + test cases, including failure/edge paths>
- Verify: <exact commands; backend tasks include `pnpm fetch:mihomo` when binaries may be absent, and `REQUIRE_MIHOMO_TESTS=1` when touching data-plane rules/geo>
- Do not touch: <explicit exclusions>
```

Split by layer and file ownership so tasks are independently reviewable (e.g. Rust core/commands → `src/services/tauri.ts` + types → store/UI → locales/tests). Tasks with shared files or a shared contract are sequential; only disjoint-file tasks may run in parallel.

## Phase 1 — Delegate Implementation

Dispatch each task (or a parallel batch of disjoint tasks) via `subagent` with `agentScope: "both"`, `agent: "worker"`, and a task prompt containing:

- The Task block above verbatim, plus the requirement restatement and acceptance criteria.
- Instruction to read `AGENTS.md` and the referenced rules first, follow `.agents/skills/add-tauri-ipc/SKILL.md` when adding IPC, and `.agents/skills/tauri-security/SKILL.md` when touching plugins/permissions/CSP/remote content.
- Instruction to add/update tests for happy + failure/edge paths and run the task's `Verify` commands.
- Instruction **not** to commit, not to edit outside `Scope`, and to report using the subagent output contract.

After each task returns: inspect `git diff` for the scoped files, confirm the reported commands actually ran, and integrate in dependency order. If a task deviates from spec or leaves failing tests, send a focused correction to a subagent (or re-dispatch) before moving on — do not accumulate broken tasks.

## Phase 2 — First-Principles Audit

Load and follow `.agents/skills/first-principles-audit/SKILL.md` against the **integrated diff** (all tasks together, including cross-task contracts).

- Main agent owns the audit verdict and the final report.
- Because implementation happened in this session, run the audit itself via `subagent` with `agentScope: "both"`, `agent: "auditor"` in a **fresh-context read-only** invocation given only: the requirement restatement + acceptance criteria, the diff/file scope, and the invariant/rule/ADR references. The auditor prompt must explicitly include `.agents/skills/first-principles-audit/SKILL.md` (to read and follow) and `.agents/skills/first-principles-audit/references/vanta-invariants.md`, require the full `Requirement Traceability Matrix`, and forbid all write operations (no edits, no `git checkout`, no formatters) — bash is limited to read-only inspection. Do not include implementer rationale. If isolation is unavailable, proceed inline and label **same-context degraded**.
- Independently verify every reported finding's reachability (`file:line` + concrete trigger path) before accepting it; drop speculative ones. Produce the required traceability matrix and severity-sorted findings.
- Do not edit code during the audit phase. Emit the audit report first.

Gate: Critical/High findings block progress. Medium findings must be fixed or explicitly accepted by the user. Low findings are optional follow-ups.

## Phase 3 — Fix Findings via Subagents

Convert accepted findings into fix tasks (one per finding or coherent group) and dispatch them via `subagent` (`agentScope: "both"`, `agent: "worker"`) to fresh subagents. Each fix prompt includes: finding severity/evidence, the failure scenario, the required minimal fix direction, and the required counterexample/regression test. Same scope, output-contract, and no-commit rules as Phase 1.

After fixes land, run the **targeted re-audit** described in `first-principles-audit` over only the modified files, previously non-`PASS` matrix rows, and new failure paths, using a fresh-context read-only auditor again. Cap audit → fix cycles at 2–3; escalate unresolved issues to the user.

## Phase 4 — Simplify

Load the `code-simplifier` skill when available and apply it **only to files touched by this requirement** (behavior-preserving; no scope creep). Dispatch via `subagent` (`agentScope: "both"`, `agent: "simplifier"`) or do it inline; the dispatch prompt must tell the subagent to load the `code-simplifier` skill (or include the fallback principles below when the skill is unavailable). Fallback principles: reduce nesting, replace nested ternaries with clear branches, remove redundant abstractions, prefer explicit readable code over dense one-liners, and never touch code outside the requirement's files. Requirements:

- No behavior, contract, or test expectation changes; tests and the comment lint must still pass afterward.
- Do not delete architectural rationale — move it to an ADR if it exists only as a comment.
- If simplification reveals a real defect, stop simplifying and route it back through Phase 3.

## Phase 5 — Verification Gate & Commit

Run the full applicable gate from `AGENTS.md` in the main agent:

- Frontend touched: `pnpm build` and `pnpm test`.
- Backend touched: `pnpm fetch:mihomo` on a fresh checkout, then `cargo check --manifest-path src-tauri/Cargo.toml` and `cargo test --manifest-path src-tauri/Cargo.toml`; reproduce CI with `RUSTFLAGS="-D warnings" cargo check --release --all-targets --manifest-path src-tauri/Cargo.toml`.
- Always: `pnpm lint:comments` and `pnpm format:check`.
- Data-plane tests: set `REQUIRE_MIHOMO_TESTS=1` when validating rules/geo behavior.

**If any gate command fails**, diagnose the source before editing:

- Failure introduced by Phase 4 simplification → revert only that simplification hunk and re-run the full gate.
- Failure caused by the implementation → dispatch a fix subagent through Phase 3 with the failing command output as evidence, then re-run the full gate.
- Never change test expectations or delete assertions to make a broken implementation pass.
- Cap gate → fix cycles at 2; if still failing, stop and escalate to the user with the exact failing output.

Then:

1. Review `git status` / `git diff --stat` against the Phase 0 baseline: no binaries (`src-tauri/binaries/mihomo-*`), secrets, private keys, or unrelated changes. Confirm ADR/docs/locale parity updates are included. Leave pre-existing unrelated changes untouched.
2. Stage only the files belonging to this requirement by explicit path (`git add <paths>`). Never use `git add -A`, `git add .`, or `git checkout -- .`; if an unrelated change overlaps a requirement file, stop and ask the user.
3. Commit once with a conventional message matching history (`feat(scope): ...`, `fix(scope): ...`, `docs: ...`); let the Husky hook run (do not set `HUSKY=0` unless intentionally bypassing).
4. Report: requirement → task list → audit verdict (matrix summary) → fixes → simplification → exact verification commands and results → commit hash. Do not push unless asked.
