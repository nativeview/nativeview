import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { stripTypeScriptTypes } from 'node:module';
import {
  findChromeBinary,
  launchHeadlessChrome,
  connectFirstPage,
  evalJs,
  stopChrome,
} from '../../../../../hosts/web-shell/e2e/cdp.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '../../../../..');
const HOST_TS_DIR = path.join(REPO_ROOT, 'packages/core/host-ts/src');
const STORAGE_TS = path.join(REPO_ROOT, 'packages/modules/storage/web/ts/storage_hybrid.generated.ts');
const STORAGE_WASM =
  process.env.NV_STORAGE_WASM ||
  path.join(
    REPO_ROOT,
    'packages/modules/storage/example/cxx/ffi/target/wasm32-unknown-unknown/debug/nv_storage_cxx_example.wasm',
  );

function resolveTsFile(baseDir, reqRel) {
  const clean = reqRel.replace(/\.js$/, '');
  const candidates = [
    path.join(baseDir, `${clean}.ts`),
    path.join(baseDir, clean, 'index.ts'),
    path.join(baseDir, reqRel),
  ];
  return candidates.find((p) => fs.existsSync(p) && fs.statSync(p).isFile()) || null;
}

function transpileTsForBrowser(filePath, rewriteHostSpecifier = false) {
  const src = fs.readFileSync(filePath, 'utf8');
  let js = stripTypeScriptTypes(src, { mode: 'strip' });
  if (rewriteHostSpecifier) {
    js = js.replaceAll("'@nativeview/host'", "'/host/index.js'").replaceAll('"@nativeview/host"', '"/host/index.js"');
  }
  return js;
}

function startBrowserHarnessServer() {
  return new Promise((resolve, reject) => {
    const server = http.createServer((req, res) => {
      const url = new URL(req.url || '/', 'http://127.0.0.1');
      if (url.pathname === '/' || url.pathname === '/index.html') {
        res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
        res.end(`<!doctype html>
<html>
<head><meta charset="utf-8"><title>NV Storage WASM Chrome Verification</title></head>
<body style="font-family:system-ui;background:#0f172a;color:#e2e8f0;padding:24px">
  <h1 id="title">NativeView StorageClient.fromWasm (Chrome CDP)</h1>
  <pre id="status">running...</pre>
  <script type="module">
    import * as nv from '/host/index.js';
    import { StorageClient, StorageBatch } from '/storage.js';
    window.__runStorageWasmTest = async () => {
      const host = new nv.DirectWasmHost();
      const resp = await fetch('/storage.wasm');
      const bytes = await resp.arrayBuffer();
      const { instance } = await WebAssembly.instantiate(bytes, host.imports());
      const client = StorageClient.fromWasm(instance.exports, host);
      try {
        const key = new TextEncoder().encode('chrome_key');
        const val = new Uint8Array([0x00, 0xca, 0xfe, 0xba, 0xbe, 0x7f]);
        const missing = client.get('chrome_ns', key);
        client.put('chrome_ns', key, val);
        const got = client.get('chrome_ns', key);
        const otherNs = client.get('other_ns', key);

        const batch = new StorageBatch();
        const k2 = new TextEncoder().encode('batch_k2');
        const v2 = new TextEncoder().encode('batch_v2');
        batch.put('chrome_ns', k2, v2);
        const tRead = batch.get('chrome_ns', k2);
        const tDel = batch.delete('chrome_ns', key);
        const replies = client.submitBatch(batch);
        const batchRead = new TextDecoder().decode(replies.read(tRead));
        const batchDel = replies.read(tDel);
        const afterDel = client.get('chrome_ns', key);

        let errCode = null;
        try { client.put('../escape', key, val); } catch (e) { errCode = e.code ?? -1; }

        const summary = {
          missingIsNull: missing === null,
          gotBytes: Array.from(got || []),
          otherNsIsNull: otherNs === null,
          batchRead,
          batchDel,
          afterDelIsNull: afterDel === null,
          errCode,
          expectedInvalidArg: nv.ModStatus.InvalidArg,
        };
        document.getElementById('status').textContent = JSON.stringify(summary, null, 2);
        return summary;
      } finally {
        client.dispose();
      }
    };
    window.__harnessReady = true;
  </script>
</body>
</html>`);
        return;
      }
      if (url.pathname === '/storage.wasm') {
        res.writeHead(200, { 'Content-Type': 'application/wasm', 'Cache-Control': 'no-store' });
        fs.createReadStream(STORAGE_WASM).pipe(res);
        return;
      }
      if (url.pathname === '/storage.js') {
        res.writeHead(200, { 'Content-Type': 'application/javascript; charset=utf-8' });
        res.end(transpileTsForBrowser(STORAGE_TS, true));
        return;
      }
      if (url.pathname.startsWith('/host/')) {
        const rel = url.pathname.slice('/host/'.length);
        const file = resolveTsFile(HOST_TS_DIR, rel);
        if (!file) {
          res.writeHead(404);
          res.end('Not found');
          return;
        }
        res.writeHead(200, { 'Content-Type': 'application/javascript; charset=utf-8' });
        res.end(transpileTsForBrowser(file, false));
        return;
      }
      res.writeHead(404);
      res.end('Not found');
    });
    server.on('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address();
      resolve({ server, port: addr.port });
    });
  });
}

test('StorageClient.fromWasm executes live Rust DirectStorageEngine + StorageBatch in real Chrome (CDP)', async (t) => {
  if (!fs.existsSync(STORAGE_WASM)) {
    t.skip(`WASM module missing: ${STORAGE_WASM}`);
    return;
  }
  let chromeBin;
  try {
    chromeBin = findChromeBinary();
  } catch {
    t.skip('Chrome binary not available');
    return;
  }

  const { server, port } = await startBrowserHarnessServer();
  let chrome;
  let cdp;
  const pageErrors = [];
  try {
    chrome = await launchHeadlessChrome(chromeBin);
    cdp = await connectFirstPage(chrome);
    cdp.on('Runtime.exceptionThrown', (p) => pageErrors.push(p.exceptionDetails?.text || 'exception'));
    await cdp.send('Page.enable');
    await cdp.send('Runtime.enable');
    await cdp.send('Page.navigate', { url: `http://127.0.0.1:${port}/` });

    const deadline = Date.now() + 10_000;
    while (Date.now() < deadline) {
      if (await evalJs(cdp, 'Boolean(window.__harnessReady)')) break;
      await new Promise((r) => setTimeout(r, 50));
    }
    const result = await evalJs(cdp, 'window.__runStorageWasmTest()');
    assert.deepEqual(pageErrors, []);
    assert.equal(result.missingIsNull, true);
    assert.deepEqual(result.gotBytes, [0x00, 0xca, 0xfe, 0xba, 0xbe, 0x7f]);
    assert.equal(result.otherNsIsNull, true);
    assert.equal(result.batchRead, 'batch_v2');
    assert.equal(result.batchDel, true);
    assert.equal(result.afterDelIsNull, true);
    assert.equal(result.errCode, result.expectedInvalidArg);
  } finally {
    if (cdp) cdp.close();
    await stopChrome(chrome);
    server.close();
  }
});
