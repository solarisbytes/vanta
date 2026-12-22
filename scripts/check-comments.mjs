#!/usr/bin/env node
// Ratchet check for narrative code comments. Doc comments (Rust ///, //!, /**,
// /*!, TypeScript JSDoc), tool directives, and SAFETY comments are exempt.
import fs from "node:fs";
import path from "node:path";

const ROOTS = ["src", "src-tauri/src"];
const EXTENSIONS = new Set([".ts", ".tsx", ".rs"]);
const BASELINE_PATH = path.resolve(".comment-baseline.json");

const USAGE = `Usage: node scripts/check-comments.mjs [options] [paths...]

Modes:
  (default)          Check narrative comment counts against .comment-baseline.json
  --list [paths...]  Print each counted narrative comment as file:line: text
  --top [n] [paths]  Show top N files (default 15) by narrative comment count
  --update           Lower .comment-baseline.json (fails if any file increased)
  --allow-increase   Allow --update to raise baselines (for scanner re-baselining)
  -h, --help         Show this help message
`;

function parseArgs(argv) {
  let mode = "check";
  let allowIncrease = false;
  let topN = 15;
  const targets = [];

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "-h" || arg === "--help") {
      return { mode: "help", allowIncrease, topN, targets };
    }
    if (arg === "--update") {
      mode = "update";
      continue;
    }
    if (arg === "--allow-increase") {
      allowIncrease = true;
      continue;
    }
    if (arg === "--list") {
      mode = "list";
      continue;
    }
    if (arg === "--top") {
      mode = "top";
      const next = argv[i + 1];
      if (next && /^\d+$/.test(next)) {
        topN = Math.max(1, Number(next));
        i++;
      }
      continue;
    }
    if (arg.startsWith("-")) {
      console.error(`Unknown option: ${arg}\n\n${USAGE}`);
      process.exit(2);
    }
    targets.push(arg);
  }

  return { mode, allowIncrease, topN, targets };
}

function toRepoRelative(filePath) {
  const rel = path.relative(process.cwd(), path.resolve(filePath));
  return rel.split(path.sep).join("/");
}

function walk(dir, out = []) {
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (entry.name === "node_modules" || entry.name === "target") continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) walk(full, out);
    else if (EXTENSIONS.has(path.extname(entry.name))) out.push(toRepoRelative(full));
  }
  return out;
}

function collectFiles(targets) {
  const raw = targets.length > 0 ? targets : ROOTS;
  const seen = new Set();
  const files = [];
  for (const target of raw) {
    if (!fs.existsSync(target)) {
      console.error(`Path not found: ${target}`);
      process.exit(2);
    }
    const stat = fs.statSync(target);
    const list = stat.isDirectory()
      ? walk(target)
      : EXTENSIONS.has(path.extname(target))
        ? [toRepoRelative(target)]
        : [];
    for (const file of list) {
      if (!seen.has(file)) {
        seen.add(file);
        files.push(file);
      }
    }
  }
  return files.sort((a, b) => a.localeCompare(b));
}

function isDirective(text) {
  return (
    /^(eslint-disable|eslint-enable|@ts-|prettier-ignore|v8 ignore|c8 ignore|istanbul ignore)/.test(
      text
    ) || /^SAFETY\b/.test(text)
  );
}

function scanFile(file) {
  const isRust = file.endsWith(".rs");
  const lines = fs.readFileSync(file, "utf8").split(/\r?\n/);
  const entries = [];
  let inBlock = false;
  let blockExempt = false;

  for (let i = 0; i < lines.length; i++) {
    const s = lines[i].trim();
    if (!s) continue;
    const lineNum = i + 1;

    if (inBlock) {
      if (!blockExempt) entries.push({ line: lineNum, text: s });
      if (s.includes("*/")) {
        inBlock = false;
        blockExempt = false;
      }
      continue;
    }

    if (isRust) {
      if (s.startsWith("///") || s.startsWith("//!")) continue;
      if (s.startsWith("//")) {
        const text = s.slice(2).trim();
        if (!isDirective(text)) entries.push({ line: lineNum, text: s });
        continue;
      }
      if (s.startsWith("/*")) {
        const isDoc = (s.startsWith("/**") && !s.startsWith("/**/")) || s.startsWith("/*!");
        const inner = s
          .slice(2)
          .replace(/\*\/.*$/, "")
          .trim();
        const exempt = isDoc || isDirective(inner);
        if (!exempt) entries.push({ line: lineNum, text: s });
        if (s.indexOf("*/", 2) === -1) {
          inBlock = true;
          blockExempt = exempt;
        }
      }
      continue;
    }

    if (s.startsWith("//")) {
      const text = s.slice(2).trim();
      if (!isDirective(text)) entries.push({ line: lineNum, text: s });
      continue;
    }

    if (s.startsWith("{/*")) {
      const inner = s
        .slice(3)
        .replace(/\*\/\}.*$/, "")
        .trim();
      const exempt = isDirective(inner);
      if (!exempt) entries.push({ line: lineNum, text: s });
      if (s.indexOf("*/}", 3) === -1 && s.indexOf("*/", 3) === -1) {
        inBlock = true;
        blockExempt = exempt;
      }
      continue;
    }

    if (s.startsWith("/*")) {
      const isDoc = s.startsWith("/**") && !s.startsWith("/**/");
      const inner = s
        .slice(2)
        .replace(/\*\/.*$/, "")
        .trim();
      const exempt = isDoc || isDirective(inner);
      if (!exempt) entries.push({ line: lineNum, text: s });
      if (s.indexOf("*/", 2) === -1) {
        inBlock = true;
        blockExempt = exempt;
      }
    }
  }
  return entries;
}

const { mode, allowIncrease, topN, targets } = parseArgs(process.argv.slice(2));

if (mode === "help") {
  process.stdout.write(USAGE);
  process.exit(0);
}

const baseline = fs.existsSync(BASELINE_PATH)
  ? JSON.parse(fs.readFileSync(BASELINE_PATH, "utf8"))
  : {};

if (mode === "list") {
  const files = collectFiles(targets);
  let total = 0;
  let matchedFiles = 0;
  for (const file of files) {
    const entries = scanFile(file);
    if (entries.length === 0) continue;
    matchedFiles++;
    total += entries.length;
    for (const entry of entries) {
      console.log(`${file}:${entry.line}: ${entry.text}`);
    }
  }
  console.log(`\nListed ${total} narrative comment lines across ${matchedFiles} files.`);
  process.exit(0);
}

if (mode === "top") {
  const files = collectFiles(targets);
  const ranked = files
    .map((file) => ({
      file,
      count: scanFile(file).length,
      budget: baseline[file] ?? 0,
    }))
    .filter((row) => row.count > 0)
    .sort((a, b) => b.count - a.count || a.file.localeCompare(b.file));

  const total = ranked.reduce((sum, r) => sum + r.count, 0);
  const shown = ranked.slice(0, topN);
  for (const row of shown) {
    console.log(
      `${String(row.count).padStart(4)} (budget ${String(row.budget).padStart(3)})  ${row.file}`
    );
  }
  console.log(
    `\nShowing top ${shown.length} of ${ranked.length} files (${total} narrative comment lines total).`
  );
  process.exit(0);
}

const files = collectFiles([]);
const counts = {};
for (const file of files) {
  const n = scanFile(file).length;
  if (n > 0) counts[file] = n;
}

const violations = [];
for (const [file, n] of Object.entries(counts)) {
  const budget = baseline[file] ?? 0;
  if (n > budget) violations.push(`${file}: ${n} > ${budget}`);
}

if (mode === "update") {
  if (violations.length > 0 && !allowIncrease) {
    console.error(
      "Refusing to raise comment budgets during --update. Resolve these files first (or pass --allow-increase only for intentional re-baselining):"
    );
    for (const v of violations) console.error(`  ${v}`);
    process.exit(1);
  }
  const sorted = Object.fromEntries(Object.entries(counts).sort(([a], [b]) => a.localeCompare(b)));
  fs.writeFileSync(BASELINE_PATH, JSON.stringify(sorted, null, 2) + "\n");
  const total = Object.values(sorted).reduce((sum, n) => sum + n, 0);
  const prevTotal = Object.values(baseline).reduce((sum, n) => sum + n, 0);
  console.log(
    `Updated .comment-baseline.json: ${Object.keys(sorted).length} files, ${total} comment lines (was ${prevTotal}).`
  );
  process.exit(0);
}

if (violations.length > 0) {
  console.error(
    "Comment budget exceeded. Delete narrative comments or move rationale to docs/adr/:"
  );
  for (const v of violations) console.error(`  ${v}`);
  process.exit(1);
}

const total = Object.values(counts).reduce((sum, n) => sum + n, 0);
const budget = Object.values(baseline).reduce((sum, n) => sum + n, 0);
console.log(
  `Comment budget OK: ${total}/${budget} narrative comment lines across ${Object.keys(counts).length} files.`
);
