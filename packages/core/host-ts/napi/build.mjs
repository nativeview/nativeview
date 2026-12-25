#!/usr/bin/env node
// Zero-dependency builder for the `@nativeview/host` Node-API addon (`nv_host_napi.node`).
// Compiles `addon.cpp` + `session.cpp` directly with the system C++20 compiler against Node's
// `node_api.h` and `packages/core/host-cxx/include/nv/generated/nv_runtime_abi.generated.h`.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const napiDir = dirname(fileURLToPath(import.meta.url));
const outDir = process.env.NV_HOST_NAPI_OUT_DIR
  ? resolve(process.env.NV_HOST_NAPI_OUT_DIR)
  : join(napiDir, 'build');
const outPath = join(outDir, 'nv_host_napi.node');

function findAbiIncludeDir() {
  if (process.env.NV_ABI_INCLUDE_DIR) {
    return resolve(process.env.NV_ABI_INCLUDE_DIR);
  }
  let cur = napiDir;
  for (let depth = 0; depth < 6; depth += 1) {
    const candidate = join(cur, 'packages', 'core', 'host-cxx', 'include');
    if (existsSync(join(candidate, 'nv/generated/nv_runtime_abi.generated.h'))) {
      return candidate;
    }
    const parent = dirname(cur);
    if (parent === cur) break;
    cur = parent;
  }
  return null;
}

const abiInclude = findAbiIncludeDir();

if (!abiInclude || !existsSync(join(abiInclude, 'nv/generated/nv_runtime_abi.generated.h'))) {
  throw new Error(
    'nv_runtime_abi.generated.h is missing; run `cargo xtask codegen abi` first or set NV_ABI_INCLUDE_DIR.',
  );
}

function findNodeIncludeDir() {
  const candidates = [
    process.env.NV_NODE_INCLUDE_DIR,
    resolve(dirname(process.execPath), '..', 'include', 'node'),
    '/opt/homebrew/include/node',
    '/usr/local/include/node',
    '/usr/include/node',
  ].filter(Boolean);
  for (const dir of candidates) {
    if (existsSync(join(dir, 'node_api.h'))) return dir;
  }
  throw new Error(
    `node_api.h not found (searched: ${candidates.join(', ')}). Set NV_NODE_INCLUDE_DIR.`,
  );
}

const nodeInclude = findNodeIncludeDir();
mkdirSync(outDir, { recursive: true });

if (process.platform === 'win32') {
  const cmakeBuildDir = join(outDir, 'cmake');
  execFileSync(
    'cmake',
    ['-S', napiDir, '-B', cmakeBuildDir, `-DNV_NODE_INCLUDE_DIR=${nodeInclude}`],
    { stdio: 'inherit' },
  );
  execFileSync('cmake', ['--build', cmakeBuildDir, '--config', 'Release'], { stdio: 'inherit' });
} else {
  const cxx = process.env.CXX || (process.platform === 'darwin' ? 'clang++' : 'c++');
  const args = [
    '-std=c++20',
    '-O2',
    '-fPIC',
    '-shared',
    '-Wall',
    '-Wextra',
    '-Werror',
    '-DNAPI_VERSION=8',
    `-I${napiDir}`,
    `-I${nodeInclude}`,
    `-I${abiInclude}`,
    join(napiDir, 'addon.cpp'),
    join(napiDir, 'modules.cpp'),
    join(napiDir, 'session.cpp'),
    '-o',
    outPath,
  ];
  if (process.platform === 'darwin') {
    args.push('-Wl,-undefined,dynamic_lookup');
  } else {
    args.push('-ldl', '-pthread');
  }
  execFileSync(cxx, args, { stdio: 'inherit' });
}

process.stdout.write(`${outPath}\n`);
