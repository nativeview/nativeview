#!/usr/bin/env node
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';

const PLATFORM_PACKAGES = {
  'darwin-arm64': { pkg: '@nativeview/cli-darwin-arm64', bin: 'nv' },
  'darwin-x64': { pkg: '@nativeview/cli-darwin-x64', bin: 'nv' },
  'linux-x64': { pkg: '@nativeview/cli-linux-x64', bin: 'nv' },
  'linux-arm64': { pkg: '@nativeview/cli-linux-arm64', bin: 'nv' },
  'win32-x64': { pkg: '@nativeview/cli-win32-x64', bin: 'nv.exe' },
};

const key = `${process.platform}-${process.arch}`;
const target = PLATFORM_PACKAGES[key];

if (!target) {
  console.error(
    `@nativeview/cli: unsupported platform '${key}'.\n` +
      `Supported prebuilt npm targets: ${Object.keys(PLATFORM_PACKAGES).join(', ')}.\n` +
      `You can install from source with Cargo: cargo install nativeview-cli --locked`,
  );
  process.exit(1);
}

const require = createRequire(import.meta.url);

function resolveBinaryPath() {
  try {
    const pkgJsonPath = require.resolve(`${target.pkg}/package.json`);
    const candidate = path.join(path.dirname(pkgJsonPath), 'bin', target.bin);
    if (existsSync(candidate)) {
      return candidate;
    }
  } catch {
    // Fall through to direct bin resolution or actionable error below.
  }

  try {
    return require.resolve(`${target.pkg}/bin/${target.bin}`);
  } catch {
    console.error(
      `@nativeview/cli: could not find prebuilt binary package '${target.pkg}' for ${key}.\n` +
        `If you installed with '--omit=optional' or '--no-optional', reinstall without that flag:\n` +
        `  npm install -g @nativeview/cli\n` +
        `Or install via Cargo: cargo install nativeview-cli --locked`,
    );
    process.exit(1);
  }
}

const binaryPath = resolveBinaryPath();
const result = spawnSync(binaryPath, process.argv.slice(2), {
  stdio: 'inherit',
});

if (result.error) {
  console.error(`@nativeview/cli: failed to launch '${binaryPath}': ${result.error.message}`);
  process.exit(1);
}

if (result.signal) {
  process.kill(process.pid, result.signal);
}

process.exit(result.status ?? 1);
