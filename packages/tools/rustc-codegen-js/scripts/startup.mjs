// Fresh --jitless interpreters, timed after file reads. The last module is the entry point.
// Usage: node scripts/startup.mjs old-shim.js old.js new-shim.js new.js
//        node scripts/startup.mjs --esm OLD_DIR NEW_DIR a.js b.js shared.js main.js
//        node scripts/startup.mjs --split OLD_DIR NEW_DIR app.js shared.js chunk_pg.js
import { strict as assert } from 'node:assert';
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import { brotliCompressSync } from 'node:zlib';

function now() {
  const { user, system } = process.cpuUsage();
  return { wall: process.hrtime.bigint(), cpu: user + system };
}
const samplesPerVersion = 31;

async function observe(mode, files) {
  assert(process.execArgv.includes('--jitless'));
  const sources = files.map(file => readFileSync(file, 'utf8'));
  if (mode === 'script') {
    const code = sources.join('\n') + '\nrust_entry();';
    const start = now();
    const script = new vm.Script(code);
    const compiled = now();
    script.runInThisContext();
    return [start, compiled, now()];
  }

  const start = now();
  const modules = new Map(files.map((file, i) => [
    file, new vm.SourceTextModule(sources[i], { identifier: file }),
  ]));
  const entry = modules.get(files.at(-1));
  const resolve = (specifier, referrer) => {
    const dependency = modules.get(join(referrer.identifier, '..', specifier));
    assert(dependency, `missing module ${specifier} imported by ${referrer.identifier}`);
    return dependency;
  };
  await entry.link(resolve);
  // A route that only imports the shim doesn't bring the primary into its graph.
  const primary = mode === '--split' ? modules.get(files[1]) : undefined;
  if (primary?.status === 'unlinked') await primary.link(resolve);
  const linked = now();
  if (primary) {
    await primary.evaluate();
    globalThis.__rt.initWbg();
  }
  await entry.evaluate();
  const end = now();
  if (mode === '--split') {
    const id = files.at(-1).match(/chunk_([\w$-]+)\.js$/)?.[1];
    assert(id && typeof globalThis.__rt.__nv_split_table[id] === 'function', 'route did not register');
  }
  return [start, linked, end];
}

function compare(mode, versions) {
  const samples = [[], []];
  let expected;
  for (let pair = 0; pair < samplesPerVersion; ++pair) {
    for (const i of pair % 2 ? [1, 0] : [0, 1]) {
      const flags = mode === 'script' ? [] : ['--experimental-vm-modules'];
      const result = spawnSync(process.execPath, [
        '--jitless', '--no-warnings', ...flags, fileURLToPath(import.meta.url),
        '--observe', mode, ...versions[i],
      ], { encoding: 'utf8' });
      assert.equal(result.status, 0, result.stderr);
      expected ??= result.stdout;
      assert.equal(result.stdout, expected, 'program output changed');
      samples[i].push(JSON.parse(result.stderr.slice(result.stderr.lastIndexOf('['))));
    }
  }
  console.log(process.version, 'V8', process.versions.v8, samplesPerVersion, 'fresh --jitless processes per version');
  for (const [i, files] of versions.entries()) {
    for (const [clock, offset] of [['wall', 0], ['CPU', 3]]) {
      const median = [0, 1, 2].map(k => samples[i].map(row => row[offset + k])
        .sort((a, b) => a - b)[Math.floor(samplesPerVersion / 2)].toFixed(3));
      console.log(files.at(-1), clock, 'median [compile + link, evaluation, total] ms', median);
    }
    for (const file of files) {
      const bytes = readFileSync(file);
      console.log(file, bytes.length, 'raw bytes,', brotliCompressSync(bytes).length, 'Brotli bytes');
    }
  }
  console.log('identical stdout:', expected.trim());
}

const args = process.argv.slice(2);
if (args[0] === '--observe') {
  const [start, compiled, end] = await observe(args[1], args.slice(2));
  const elapsed = (key, units) => [
    compiled[key] - start[key], end[key] - compiled[key], end[key] - start[key],
  ].map(n => Number(n) / units);
  process.stderr.write(JSON.stringify([...elapsed('wall', 1e6), ...elapsed('cpu', 1e3)]));
} else if (['--esm', '--split'].includes(args[0])) {
  const [mode, before, after, ...names] = args;
  assert(names.length >= (mode === '--split' ? 2 : 1), 'expected two directories and module names, entry last');
  compare(mode, [before, after].map(dir => ['shim.js', ...names].map(name => join(dir, name))));
} else {
  assert.equal(args.length, 4, 'expected old-shim.js old.js new-shim.js new.js');
  compare('script', [args.slice(0, 2), args.slice(2)]);
}
