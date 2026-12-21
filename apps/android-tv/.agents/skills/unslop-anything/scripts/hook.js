#!/usr/bin/env node
"use strict";

const fs = require("fs");
const path = require("path");

function finish(output) {
  if (output) process.stdout.write(JSON.stringify(output));
  process.exit(0);
}

function projectRootFor(file) {
  let dir = path.dirname(path.resolve(file));
  for (;;) {
    for (const name of [".unslop-anything", ".unslopovich"]) {
      try {
        if (fs.statSync(path.join(dir, name)).isDirectory()) return dir;
      } catch {}
    }
    const up = path.dirname(dir);
    if (up === dir) return null;
    dir = up;
  }
}

function isTestOrStory(file, root, { TEST_FILE, TEST_FILE_NATIVE, TEST_DIR }) {
  const name = path.basename(file);
  if (TEST_FILE.test(name) || TEST_FILE_NATIVE.test(name)) return true;
  const rel = path.relative(path.resolve(root), path.dirname(path.resolve(file)));
  if (!rel || rel.startsWith("..") || path.isAbsolute(rel)) return false;
  return rel.split(path.sep).some((part) => TEST_DIR.test(part));
}

function run() {
  let payload;
  try {
    payload = JSON.parse(fs.readFileSync(0, "utf8"));
  } catch {
    return finish();
  }
  const file = payload && payload.tool_input && payload.tool_input.file_path;
  if (typeof file !== "string" || !file) return finish();
  const detect = require("./detect.js");
  if (!detect.stackForFile(file) || !fs.existsSync(file)) return finish();
  const always = process.argv.includes("--always");
  const projectRoot = projectRootFor(file);
  if (!always && !projectRoot) return finish();
  if (isTestOrStory(file, projectRoot || process.cwd(), detect)) return finish();
  let findings;
  try {
    findings = detect.scan([file]).findings;
  } catch {
    return finish();
  }
  if (!findings.length) return finish();
  const name = path.basename(file);
  const shown = findings.slice(0, 10).map((f) => `- line ${f.line}, ${f.rule} (${f.severity}): ${f.message} Fix: ${f.fix}`);
  const more = findings.length > 10 ? `\n(${findings.length - 10} more: run the detector on the file to see them.)` : "";
  const context = `unslop-anything checked ${name} after the edit: ${findings.length} finding${findings.length === 1 ? "" : "s"}.\n${shown.join("\n")}${more}\nEach is a lead, not a verdict: confirm it in context, fix it now, or silence a false positive with an unslop-anything-ignore comment naming the rule.`;
  return finish({ hookSpecificOutput: { hookEventName: "PostToolUse", additionalContext: context } });
}

try {
  run();
} catch {
  finish();
}
