#!/usr/bin/env node
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { execFileSync } from "node:child_process";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const violations = [];

const paletteRe = /\b(?:bg|text|border|ring|from|via|to)-(?:indigo|purple|violet)-\d{2,3}\b/;
const typeRe = /\b(?:text-\[\d+(?:\.\d+)?px\]|text-sm\b)/;
const monoRe = /\bfont-mono-num\b/;
const rawElementRe = /<(?:button|input|select|textarea|table)\b/;
const iconRe = /<Icon\b[\s\S]*?>/g;
const classNameAttrRe = /className=(?:"[^"]*"|'[^']*'|\{[\s\S]*?\})/g;
const iconSizeRe = /\b(?:h|w)-(?:\d|\[)/;

function rel(file) {
  return path.relative(ROOT, file).split(path.sep).join("/");
}

function report(file, line, message) {
  violations.push(`${file}${line ? `:${line}` : ""}: ${message}`);
}

function lineOf(text, index) {
  return text.slice(0, index).split("\n").length;
}

function walk(dir, extensions, out = []) {
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) walk(full, extensions, out);
    else if (extensions.has(path.extname(entry.name))) out.push(full);
  }
  return out;
}

function reportFirstMatch(file, text, regex, message) {
  const match = regex.exec(text);
  if (match) report(file, lineOf(text, match.index), message);
}

function checkFrontend() {
  const files = walk(path.join(ROOT, "src"), new Set([".ts", ".tsx", ".css"]));

  for (const file of files) {
    const repoPath = rel(file);
    const text = fs.readFileSync(file, "utf8");
    const isTest = /\.test\.[^.]+$/.test(repoPath);
    const inUi = repoPath.startsWith("src/components/ui/");
    const inStyles = repoPath.startsWith("src/styles/");
    const isTauriService = repoPath === "src/services/tauri.ts";

    reportFirstMatch(repoPath, text, paletteRe, "banned Tailwind palette (indigo/purple/violet)");
    reportFirstMatch(repoPath, text, typeRe, "banned type size utility (use design tokens)");

    if (!inUi && !inStyles) {
      reportFirstMatch(repoPath, text, monoRe, "font-mono-num is only allowed in ui primitives");
    }

    if (repoPath.endsWith(".tsx") && !inUi) {
      reportFirstMatch(
        repoPath,
        text,
        rawElementRe,
        "raw form/table element outside src/components/ui/"
      );
    }

    if (repoPath.endsWith(".tsx")) {
      for (const match of text.matchAll(iconRe)) {
        const classNames = [...match[0].matchAll(classNameAttrRe)];
        if (classNames.some((className) => iconSizeRe.test(className[0]))) {
          report(
            repoPath,
            lineOf(text, match.index),
            "icon size must use <Icon size> instead of h-/w- classes"
          );
        }
      }
    }

    if (!isTest && !isTauriService) {
      reportFirstMatch(
        repoPath,
        text,
        /\binvoke\s*\(/,
        "invoke() must go through src/services/tauri.ts"
      );
      reportFirstMatch(
        repoPath,
        text,
        /\blisten\s*\(/,
        "listen() must go through src/services/tauri.ts"
      );
      reportFirstMatch(
        repoPath,
        text,
        /(?:from\s+|import\s*\(\s*)["']@tauri-apps\/api\/(?:core|event)["']/,
        "@tauri-apps/api core/event imports must go through src/services/tauri.ts"
      );
    }
  }

  return files.length;
}

function checkTrackedFiles() {
  try {
    const tracked = execFileSync("git", ["ls-files"], { cwd: ROOT, encoding: "utf8" }).split(
      /\r?\n/
    );
    for (const file of tracked) {
      if (!file) continue;
      if (file.startsWith("src-tauri/binaries/") && file !== "src-tauri/binaries/.gitkeep") {
        report(file, 0, "binaries must not be tracked in git");
      }
      if (file.startsWith(".tauri/")) report(file, 0, "signing keys must not be tracked in git");
      if (/^client_secret.*\.json$/.test(path.basename(file))) {
        report(file, 0, "OAuth client secrets must not be tracked in git");
      }
      if (/\.(?:key|pem|p12)$/.test(file)) {
        report(file, 0, "private keys/certificates must not be tracked in git");
      }
    }
  } catch (error) {
    report(".", 0, `unable to inspect tracked files with git ls-files: ${error.message}`);
  }
}

function parseWorkflowJobs(lines) {
  const jobs = [];
  let inJobs = false;
  let current = null;

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (/^\s*#/.test(line)) continue;
    if (/^jobs:\s*$/.test(line)) {
      inJobs = true;
      continue;
    }
    if (inJobs && /^\S/.test(line)) {
      inJobs = false;
      current = null;
    }
    if (!inJobs) continue;

    const jobMatch = /^  ([A-Za-z0-9_-]+):\s*$/.exec(line);
    if (jobMatch) {
      current = { name: jobMatch[1], lines: [] };
      jobs.push(current);
    } else if (current) {
      current.lines.push({ line: i + 1, text: line });
    }
  }

  return jobs;
}

function checkWorkflows() {
  const dir = path.join(ROOT, ".github/workflows");
  if (!fs.existsSync(dir)) return 0;

  const files = fs.readdirSync(dir).filter((name) => /\.ya?ml$/.test(name));
  for (const file of files) {
    const repoPath = `.github/workflows/${file}`;
    const lines = fs.readFileSync(path.join(dir, file), "utf8").split(/\r?\n/);
    for (const job of parseWorkflowJobs(lines)) {
      const cargo = job.lines.find((entry) => /\bcargo\s+(?:check|build|test)\b/.test(entry.text));
      if (!cargo) continue;
      const prepare = job.lines.find((entry) =>
        /^\s*uses:\s*\.\/\.github\/actions\/prepare-mihomo\b/.test(entry.text)
      );
      if (!prepare || prepare.line > cargo.line) {
        report(repoPath, cargo.line, `job "${job.name}" runs cargo without prepare-mihomo first`);
      }
    }
  }

  return files.length;
}

function collectCommandNames() {
  const commandNames = new Map();
  for (const file of walk(path.join(ROOT, "src-tauri/src/commands"), new Set([".rs"]))) {
    const lines = fs.readFileSync(file, "utf8").split(/\r?\n/);
    for (let i = 0; i < lines.length; i++) {
      if (!/^\s*#\[tauri::command(?:\(|])/.test(lines[i])) continue;
      const fnLine = lines.slice(i + 1, i + 8).find((line) => /\bfn\s+[A-Za-z0-9_]+/.test(line));
      const fnMatch = fnLine && /\bfn\s+([A-Za-z0-9_]+)/.exec(fnLine);
      if (fnMatch) commandNames.set(fnMatch[1], `${rel(file)}:${i + 1}`);
    }
  }
  return commandNames;
}

function checkCommandRegistration() {
  const commandNames = collectCommandNames();
  const libFile = path.join(ROOT, "src-tauri/src/lib.rs");
  if (!fs.existsSync(libFile)) return commandNames.size;

  const libText = fs.readFileSync(libFile, "utf8");
  const marker = "tauri::generate_handler![";
  const start = libText.indexOf(marker);
  if (start === -1) {
    report("src-tauri/src/lib.rs", 0, "missing tauri::generate_handler![...]");
    return commandNames.size;
  }

  const end = libText.indexOf("])", start);
  const block = libText.slice(start + marker.length, end === -1 ? undefined : end);
  const registered = new Set();
  for (const match of block.matchAll(/commands::(?:[A-Za-z0-9_]+::)*([A-Za-z0-9_]+)/g)) {
    registered.add(match[1]);
  }
  for (const [name, location] of commandNames) {
    if (registered.has(name)) continue;
    const [file, line] = location.split(":");
    report(file, Number(line), `command ${name} is not registered in generate_handler!`);
  }

  return commandNames.size;
}

const frontendCount = checkFrontend();
checkTrackedFiles();
const workflowCount = checkWorkflows();
const commandCount = checkCommandRegistration();

if (violations.length > 0) {
  console.error("Architecture check failed:");
  for (const violation of violations) console.error(`  ${violation}`);
  process.exit(1);
}

console.log(
  `Architecture checks OK: ${frontendCount} frontend files, ${commandCount} commands, ${workflowCount} workflows.`
);
