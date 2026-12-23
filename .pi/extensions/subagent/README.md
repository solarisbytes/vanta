# Subagent extension (vendored)

Copied from `@earendil-works/pi-coding-agent` 1.11.0 (`examples/extensions/subagent/`, MIT),
then extended with a git guard: child processes run with `PI_SUBAGENT=1`, and the extension
blocks `bash` tool calls that stage, commit, push, or otherwise mutate git state.

Agent roles live in `.pi/agents/` (`worker`, `auditor`, `simplifier`).
