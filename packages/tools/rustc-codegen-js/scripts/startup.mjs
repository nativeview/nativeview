// Run each observation in a new interpreter. Exclude process startup and disk I/O, include
// V8 parsing, static initialization and the first call through the compiled entry point.
// Usage: node scripts/startup.mjs old-shim.js old.js new-shim.js new.js
import { spawnSync } from 'node:child_process';
import { readFileSync, statSync } from 'node:fs';
import { Script } from 'node:vm';
import { fileURLToPath } from 'node:url';
import { strict as assert } from 'node:assert';

const args = process.argv.slice(2);
if (args.length === 2) {
  assert(process.execArgv.includes('--jitless'));
  const [shim, app] = args.map(path => readFileSync(path, 'utf8'));
  const code = shim + '\n' + app + '\nrust_entry();';
  const start = process.hrtime.bigint();
  const script = new Script(code);
  const compiled = process.hrtime.bigint();
  script.runInThisContext();
  const end = process.hrtime.bigint();
  process.stderr.write(JSON.stringify([compiled - start, end - compiled, end - start].map(n => Number(n) / 1e6)));
} else {
  assert.equal(args.length, 4, 'expected old-shim.js old.js new-shim.js new.js');
  const files = [args.slice(0, 2), args.slice(2)];
  const samples = [[], []];
  let expected;
  for (let pair = 0; pair < 31; ++pair) {
    for (const i of pair % 2 ? [1, 0] : [0, 1]) {
      const result = spawnSync(process.execPath, ['--jitless', '--no-warnings', fileURLToPath(import.meta.url), ...files[i]], { encoding: 'utf8' });
      assert.equal(result.status, 0, result.stderr);
      expected ??= result.stdout;
      assert.equal(result.stdout, expected, 'program output changed');
      samples[i].push(JSON.parse(result.stderr.slice(result.stderr.lastIndexOf('['))));
    }
  }
  console.log(process.version, 'V8', process.versions.v8, '31 fresh --jitless processes per version');
  for (const [i, [shim, app]] of files.entries()) {
    const median = [0, 1, 2].map(k => samples[i].map(row => row[k]).sort((a, b) => a - b)[15].toFixed(3));
    console.log(app, statSync(app).size, 'bytes +', statSync(shim).size, 'shim bytes, median [compile, init + entry, total] ms', median);
  }
  console.log('identical stdout:', expected.trim());
}
