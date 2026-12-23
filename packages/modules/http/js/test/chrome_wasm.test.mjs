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
const HTTP_TS = path.join(REPO_ROOT, 'packages/modules/http/web/ts/http_hybrid.generated.ts');
const HTTP_WASM =
  process.env.NV_HTTP_WASM ||
  path.join(
    REPO_ROOT,
    'target/wasm32-unknown-unknown/debug/nativeview_http.wasm',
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
      if (url.pathname === '/api/hello') {
        res.writeHead(200, {
          'Content-Type': 'text/plain',
          'X-Test-Server': 'chrome-cdp-loopback',
        });
        res.end('hello-from-chrome-http-server');
        return;
      }
      if (url.pathname === '/api/echo' && req.method === 'POST') {
        const chunks = [];
        req.on('data', (c) => chunks.push(c));
        req.on('end', () => {
          const text = Buffer.concat(chunks).toString('utf8');
          res.writeHead(200, { 'Content-Type': 'text/plain' });
          res.end(`echo:${text}`);
        });
        return;
      }
      if (url.pathname === '/api/slow') {
        const timer = setTimeout(() => {
          res.writeHead(200, { 'Content-Type': 'text/plain' });
          res.end('late');
        }, 5_000);
        req.on('close', () => clearTimeout(timer));
        return;
      }
      if (url.pathname === '/' || url.pathname === '/index.html') {
        res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
        res.end(`<!doctype html>
<html>
<head><meta charset="utf-8"><title>NV HTTP WASM Chrome Verification</title></head>
<body style="font-family:system-ui;background:#0f172a;color:#e2e8f0;padding:24px">
  <h1>NativeView HttpClient.fromWasm (Chrome CDP)</h1>
  <pre id="status">running...</pre>
  <script type="module">
    import * as nv from '/host/index.js';
    import {
      HttpClient,
      HttpMethod,
      HttpProtocol,
      decodeHttpRequestWire,
      encodeHttpResponseWire,
    } from '/http.js';

    const METHODS = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS'];
    const baseReq = (r) => ({
      sessionId: 0n,
      customMethod: null,
      bodySource: null,
      connectTimeoutMs: 0,
      readTimeoutMs: 0,
      redirectPolicyOverride: null,
      cachePolicyOverride: null,
      webOptions: null,
      ...r,
    });

    window.__runHttpWasmTest = async () => {
      const host = new nv.DirectWasmHost();
      let wasmExports;
      const controllers = new Map();
      const resp = await fetch('/http.wasm');
      const bytes = await resp.arrayBuffer();
      const { instance } = await WebAssembly.instantiate(bytes, {
        ...host.imports(),
        nv_http_fetch: {
          start_fetch(requestId, reqPtr, reqLen) {
            const slice = new Uint8Array(wasmExports.memory.buffer, reqPtr, reqLen).slice();
            const r = new nv.WireReader(slice);
            const req = decodeHttpRequestWire(r);
            r.requireEnd();
            const ac = new AbortController();
            controllers.set(requestId, ac);
            (async () => {
              try {
                const f = await fetch(req.url, {
                  method: METHODS[req.method] ?? 'GET',
                  headers: req.headers.map((h) => [h.name, h.value]),
                  body: req.method === 0 || req.method === 5 || req.body.length === 0 ? undefined : req.body.slice(),
                  signal: ac.signal,
                });
                const hdrs = [];
                f.headers.forEach((value, name) => hdrs.push({ name, value }));
                const body = new Uint8Array(await f.arrayBuffer());
                const w = new nv.WireWriter();
                encodeHttpResponseWire(w, {
                  status: f.status,
                  headers: hdrs,
                  body,
                  finalUrl: f.url || req.url,
                  protocol: HttpProtocol.Unknown,
                  metrics: null,
                });
                const out = w.toBytes();
                const ptr = wasmExports.nv_hybrid_alloc(out.byteLength);
                try {
                  new Uint8Array(wasmExports.memory.buffer, ptr, out.byteLength).set(out);
                  wasmExports.nv_http_wasm_complete(requestId, 0, ptr, out.byteLength);
                } finally {
                  wasmExports.nv_hybrid_free(ptr, out.byteLength);
                }
              } catch {
                const code = ac.signal.aborted ? nv.ModStatus.Cancelled : nv.ModStatus.IoError;
                wasmExports.nv_http_wasm_complete(requestId, code, 0, 0);
              } finally {
                controllers.delete(requestId);
              }
            })();
            return 0;
          },
          cancel_fetch(requestId) {
            controllers.get(requestId)?.abort();
            controllers.delete(requestId);
          },
        },
      });
      wasmExports = instance.exports;
      const client = HttpClient.fromWasm(wasmExports, host);
      try {
        const origin = location.origin;
        const getResp = await client.send(baseReq({
          method: HttpMethod.Get,
          url: origin + '/api/hello',
          headers: [{ name: 'X-Caller', value: 'chrome-wasm' }],
          body: new Uint8Array(0),
          timeoutMs: 5000,
          maxResponseBytes: 65536,
          followRedirects: true,
        }));
        const postResp = await client.send(baseReq({
          method: HttpMethod.Post,
          url: origin + '/api/echo',
          headers: [{ name: 'Content-Type', value: 'text/plain' }],
          body: new TextEncoder().encode('chrome-payload'),
          timeoutMs: 5000,
          maxResponseBytes: 65536,
          followRedirects: false,
        }));
        const ac = new AbortController();
        setTimeout(() => ac.abort(), 50);
        let cancelCode = null;
        try {
          await client.send(baseReq({
            method: HttpMethod.Get,
            url: origin + '/api/slow',
            headers: [],
            body: new Uint8Array(0),
            timeoutMs: 5000,
            maxResponseBytes: 65536,
            followRedirects: false,
          }), { signal: ac.signal });
        } catch (e) {
          cancelCode = e.code ?? -1;
        }
        const summary = {
          getStatus: getResp.status,
          getBody: new TextDecoder().decode(getResp.body),
          getServerHeader: getResp.headers.find((h) => h.name.toLowerCase() === 'x-test-server')?.value || null,
          postStatus: postResp.status,
          postBody: new TextDecoder().decode(postResp.body),
          cancelCode,
          expectedCancelled: nv.ModStatus.Cancelled,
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
      if (url.pathname === '/http.wasm') {
        res.writeHead(200, { 'Content-Type': 'application/wasm', 'Cache-Control': 'no-store' });
        fs.createReadStream(HTTP_WASM).pipe(res);
        return;
      }
      if (url.pathname === '/http.js') {
        res.writeHead(200, { 'Content-Type': 'application/javascript; charset=utf-8' });
        res.end(transpileTsForBrowser(HTTP_TS, true));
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

test('HttpClient.fromWasm executes live Rust wasm32 + fetch() + AbortSignal in real Chrome (CDP)', async (t) => {
  if (!fs.existsSync(HTTP_WASM)) {
    t.skip(`WASM module missing: ${HTTP_WASM}`);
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
    const result = await evalJs(cdp, 'window.__runHttpWasmTest()');
    assert.deepEqual(pageErrors, []);
    assert.equal(result.getStatus, 200);
    assert.equal(result.getBody, 'hello-from-chrome-http-server');
    assert.equal(result.getServerHeader, 'chrome-cdp-loopback');
    assert.equal(result.postStatus, 200);
    assert.equal(result.postBody, 'echo:chrome-payload');
    assert.equal(result.cancelCode, result.expectedCancelled);
  } finally {
    if (cdp) cdp.close();
    await stopChrome(chrome);
    server.close();
  }
});
