#!/usr/bin/env node
// Shared fast (< 15 ms) spec-binding freshness guard for SwiftPM, Flutter, Dart, npm, and C++
// scripts. Checks `nv_spec.generated.stamp` (SHA-256 of spec inputs, ID scheme, generated leaf
// outputs, and core codegen/hash mtimes).
//
// Usage:
//   node scripts/lib/verify-spec-stamp.mjs [--check] [--leaf <apple|android|cxx|dart|web>] <crate-dir>...
//
// Behaviour:
// - If `NV_SKIP_CODEGEN=1` is set, exits 0 immediately.
// - If stamp + inputs + outputs are fresh, exits 0 without invoking Cargo.
// - On drift:
//   - If `--check` or `NV_CODEGEN_CHECK=1`, fails loudly with exit code 1.
//   - Otherwise runs `cargo build --locked -p <pkg>...` to regenerate via each crate's `build.rs`,
//     then re-verifies every stamp and exits 1 if drift remains.

import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(SCRIPT_DIR, '../..');
const EXPECTED_SCHEME = 'xxh64-v1:0x10000000:0x0FFFFFFF:abi=1';

function envEnabled(name) {
  const v = (process.env[name] ?? '').trim();
  return v === '1' || v === 'true' || v === 'TRUE' || v === 'yes' || v === 'YES';
}

if (envEnabled('NV_SKIP_CODEGEN')) {
  process.exit(0);
}

let checkOnly = envEnabled('NV_CODEGEN_CHECK');
let leafFilter = '';
const crateArgs = [];

for (let i = 2; i < process.argv.length; i += 1) {
  const arg = process.argv[i];
  if (arg === '--check') {
    checkOnly = true;
  } else if (arg === '--leaf') {
    leafFilter = process.argv[++i] ?? '';
  } else if (arg.startsWith('--leaf=')) {
    leafFilter = arg.slice('--leaf='.length);
  } else if (arg === '-h' || arg === '--help') {
    console.log('Usage: verify-spec-stamp.mjs [--check] [--leaf <apple|android|cxx|dart|web>] <crate-dir>...');
    process.exit(0);
  } else {
    crateArgs.push(arg);
  }
}

if (crateArgs.length === 0) {
  process.exit(0);
}

function sha256File(filePath) {
  const h = createHash('sha256');
  h.update(fs.readFileSync(filePath));
  return h.digest('hex');
}

function walkLatestMtime(dir) {
  let latest = 0;
  if (!fs.existsSync(dir)) return latest;
  const stack = [dir];
  while (stack.length > 0) {
    const cur = stack.pop();
    for (const entry of fs.readdirSync(cur, { withFileTypes: true })) {
      const full = path.join(cur, entry.name);
      if (entry.isDirectory()) {
        stack.push(full);
      } else if (entry.isFile()) {
        const m = fs.statSync(full).mtimeMs;
        if (m > latest) latest = m;
      }
    }
  }
  return latest;
}

const coreMtime = Math.max(
  walkLatestMtime(path.join(REPO_ROOT, 'packages/core/hash/src')),
  walkLatestMtime(path.join(REPO_ROOT, 'packages/core/hybrid-spec/src')),
  walkLatestMtime(path.join(REPO_ROOT, 'packages/core/codegen/src')),
  walkLatestMtime(path.join(REPO_ROOT, 'packages/core/codegen/templates')),
);

function parseSpecPackageName(crateDir) {
  const cargoToml = path.join(crateDir, 'Cargo.toml');
  if (!fs.existsSync(cargoToml)) return null;
  const text = fs.readFileSync(cargoToml, 'utf8');
  if (!/^\[package\.metadata\.nativeview\]\s*$/m.test(text)) return null;
  if (!/^\s*spec\s*=\s*"[^"]+"/m.test(text)) return null;
  const m = text.match(/^\[package\][\s\S]*?^\s*name\s*=\s*"([^"]+)"/m);
  return m ? m[1] : null;
}

function verifyCrate(crateDir) {
  const stampPath = path.join(crateDir, 'nv_spec.generated.stamp');
  if (!fs.existsSync(stampPath)) {
    return `missing ${path.relative(REPO_ROOT, stampPath)}`;
  }
  const stampMtime = fs.statSync(stampPath).mtimeMs;
  if (coreMtime > stampMtime) {
    return `core codegen/hash sources changed after ${path.basename(stampPath)}`;
  }
  const lines = fs.readFileSync(stampPath, 'utf8').split(/\r?\n/);
  let sawFormat = false;
  let sawScheme = false;
  let inputCount = 0;

  for (const raw of lines) {
    const line = raw.trim();
    if (!line) continue;
    if (line.startsWith('format=')) {
      if (line !== 'format=1') return `unsupported stamp format (${line})`;
      sawFormat = true;
    } else if (line.startsWith('id_scheme=')) {
      if (line !== `id_scheme=${EXPECTED_SCHEME}`) {
        return `ID scheme drifted (${line}, expected ${EXPECTED_SCHEME})`;
      }
      sawScheme = true;
    } else if (line.startsWith('input=')) {
      const rest = line.slice('input='.length);
      const sep = rest.lastIndexOf(' ');
      if (sep <= 0) return `malformed stamp input line (${line})`;
      const rel = rest.slice(0, sep);
      const want = rest.slice(sep + 1);
      const full = path.join(crateDir, rel);
      if (!fs.existsSync(full)) return `missing spec input ${rel}`;
      if (sha256File(full) !== want) return `spec input ${rel} changed since bindings were generated`;
      inputCount += 1;
    } else if (line.startsWith('output=')) {
      const rest = line.slice('output='.length);
      const sep = rest.lastIndexOf(' ');
      if (sep <= 0) return `malformed stamp output line (${line})`;
      const rel = rest.slice(0, sep);
      if (leafFilter && !rel.startsWith(`${leafFilter}/`)) continue;
      const want = rest.slice(sep + 1);
      const full = path.join(crateDir, rel);
      if (!fs.existsSync(full)) return `missing generated binding ${rel}`;
      if (sha256File(full) !== want) return `stale generated binding ${rel} (hash mismatch)`;
    }
  }
  if (!sawFormat || !sawScheme || inputCount === 0) {
    return `incomplete ${path.basename(stampPath)}`;
  }
  return null;
}

const drifted = [];
for (const rawDir of crateArgs) {
  const crateDir = path.resolve(REPO_ROOT, rawDir);
  const pkg = parseSpecPackageName(crateDir);
  if (!pkg) continue;
  const reason = verifyCrate(crateDir);
  if (reason) drifted.push({ crateDir, pkg, reason });
}

if (drifted.length === 0) {
  process.exit(0);
}

if (checkOnly) {
  for (const d of drifted) {
    console.error(`[nv-spec-stamp] DRIFT in ${d.pkg}: ${d.reason}`);
  }
  console.error(
    `Run \`cargo build --locked ${drifted.map((d) => `-p ${d.pkg}`).join(' ')}\` to regenerate.`,
  );
  process.exit(1);
}

const uniquePkgs = [...new Set(drifted.map((d) => d.pkg))];
for (const d of drifted) {
  console.error(`[nv-spec-stamp] regenerating ${d.pkg} (${d.reason})`);
}
execFileSync('cargo', ['build', '--locked', ...uniquePkgs.flatMap((p) => ['-p', p])], {
  cwd: REPO_ROOT,
  stdio: 'inherit',
});

let remaining = drifted.filter((d) => verifyCrate(d.crateDir) !== null);
if (remaining.length > 0) {
  // Cargo's build-script fingerprint may already be fresh if a generated file was deleted or left
  // stale by a branch switch without touching `src/spec.rs`.
  console.error('[nv-spec-stamp] forcing spec sync via `cargo xtask codegen specs`...');
  execFileSync('cargo', ['run', '--locked', '-p', 'nativeview-xtask', '--', 'codegen', 'specs'], {
    cwd: REPO_ROOT,
    stdio: 'inherit',
  });
  remaining = drifted.filter((d) => verifyCrate(d.crateDir) !== null);
}

if (remaining.length > 0) {
  for (const d of remaining) {
    console.error(`[nv-spec-stamp] STILL DRIFTED in ${d.pkg} after rebuild: ${verifyCrate(d.crateDir)}`);
  }
  process.exit(1);
}
