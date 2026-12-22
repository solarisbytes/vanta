---
name: delete-comment
description: Audit and remove low-value code comments in Vanta — extract counted comments, encode local invariants in code or tests, move architectural rationale into docs/adr, and ratchet .comment-baseline.json. Use when asked to audit or delete comments, when `pnpm lint:comments` fails, or when migrating comment rationale into ADRs.
---

# Delete Comments

Repeatable workflow for keeping comments valuable across `src/**` and `src-tauri/src/**`.
Classify every counted comment before editing; never delete an invariant until it lives in code, a test, or an ADR.

## 1. Scope and extract

Use `scripts/check-comments.mjs` as the single source of truth for both counted lines and exemptions (doc comments, `// SAFETY:`, and tool directives):

- Inspect the biggest targets first: `node scripts/check-comments.mjs --top` (or `--top 20 <dir>`).
- Extract every counted comment in scope: `node scripts/check-comments.mjs --list [paths...]`.
- Batch large scopes (full repo, or files with >30 comment lines) by subsystem or top-N files instead of auditing everything at once.

**Completion criterion**: Every counted comment block in the target scope is accounted for in a classification table (`file:line | Category | Action`) before making edits.

## 2. Classify each comment

Read the surrounding implementation and callers — never classify a comment from the single line alone:

- **Tautology** — restates what the code already says (section dividers, JSX labels, test step headings).
- **Stale** — references removed code, outdated behavior, or obsolete workarounds.
- **Covered** — repeats rationale already documented in `docs/adr/` (check `docs/adr/README.md` first).
- **Local Invariant** — non-obvious constraint local to one function/component (e.g. StrictMode commit timing, lock coalescing, validation edge case).
- **Architectural Decision** — cross-cutting invariant, lifecycle ordering, platform quirk, trust boundary, or persistence contract that governs multiple paths or future changes.
- **Excuse** — `TODO`, `FIXME`, `HACK`, `for now`, or `temporary` rationalizing a shortcut.

## 3. Act on each category

- **Tautology / Stale / Covered**: delete the comment.
- **Local Invariant** (in priority order):
  1. Express the constraint in code or a regression test (assertion, `debug_assert!`, named constant/helper, or counterexample test), then delete the comment.
  2. Promote to a doc comment (`///`, `//!`, or `/** ... */`) **only** when it documents a genuine item or module API contract. Never convert an implementation comment into a doc comment just to evade the linter.
  3. If deleting a concise local invariant would risk silent regression and neither code structure nor a test can express it cleanly, leave it within the file's existing budget rather than creating a noisy micro-ADR.
- **Architectural Decision**: check `docs/adr/README.md` first.
  - If an existing ADR already owns the topic, update it rather than creating a duplicate number.
  - Otherwise add the next numbered ADR following the template in `docs/adr/README.md`, and link it from `AGENTS.md` when it adds or changes an architectural invariant.
  - Delete the inline narrative comment once the ADR captures it.
- **Excuse**: verify whether the hack is stale (delete) or trivially fixable now. For remaining real debt, list the excuses and confirm with the user before creating GitHub issues (`gh issue create`), then delete the comment once fixed or tracked.

## 4. Ratchet the comment budget

Lower `.comment-baseline.json` after deleting comments:

```bash
node scripts/check-comments.mjs --update
```

`--update` is a strict downward ratchet and fails if any file exceeds its baseline. Never pass `--allow-increase` during cleanup (it is reserved for intentional scanner re-baselining). Commit `.comment-baseline.json` with the deletions.

## 5. Verify

Always run:

- `pnpm lint:comments`
- `pnpm format:check`

Run the applicable verification gate from `AGENTS.md` for touched layers:

- `src/**` touched → `pnpm build` and `pnpm test`
- `src-tauri/**` touched → `cargo check --manifest-path src-tauri/Cargo.toml` and `cargo test --manifest-path src-tauri/Cargo.toml` (plus `RUSTFLAGS="-D warnings" cargo check --release --all-targets` if Rust code or tests were added/edited)

Keep production runtime behavior unchanged — edits are limited to comment deletions, ADRs, and behavior-preserving tests, assertions, or renames that replace deleted invariant comments.
