import { strict as assert } from 'node:assert';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

test('split startup initializes the primary even without a route-to-primary import', t => {
  const root = fileURLToPath(new URL('../build/', import.meta.url));
  mkdirSync(root, { recursive: true });
  const dir = mkdtempSync(join(root, 'startup-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const files = ['shim.js', 'app.js', 'chunk_page.js'].map(name => join(dir, name));
  writeFileSync(files[0], 'export const rt=globalThis.__rt={__nv_split_table:{}};');
  writeFileSync(files[1], 'import{rt}from"./shim.js";rt.initWbg=()=>rt.ready=true;');
  for (const prefix of ['', 'import "./app.js";']) {
    writeFileSync(files[2], prefix + 'import{rt}from"./shim.js";if(rt.ready)rt.__nv_split_table.page=()=>1;');
    const result = spawnSync(process.execPath, [
      '--experimental-vm-modules', '--jitless', '--no-warnings',
      fileURLToPath(new URL('./startup.mjs', import.meta.url)), '--observe', '--split', ...files,
    ], { encoding: 'utf8' });
    assert.equal(result.status, 0, result.stderr);
    const timings = JSON.parse(result.stderr.slice(result.stderr.lastIndexOf('[')));
    assert.equal(timings.length, 6);
    assert(timings.every(ms => Number.isFinite(ms) && ms >= 0));
    for (const offset of [0, 3]) {
      assert(Math.abs(timings[offset] + timings[offset + 1] - timings[offset + 2]) < 1e-6);
    }
  }
});
