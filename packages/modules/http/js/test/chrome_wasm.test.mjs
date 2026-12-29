import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import crypto from 'node:crypto';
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
const HTTP_DIR = path.join(REPO_ROOT, 'packages/modules/http');
const HTTP_WASM =
  process.env.NV_HTTP_WASM ||
  path.join(REPO_ROOT, 'target/wasm32-unknown-unknown/debug/nativeview_http.wasm');

function resolveTsFile(baseDir, reqRel) {
  const clean = reqRel.replace(/\.js$/, '');
  const candidates = [
    path.join(baseDir, `${clean}.ts`),
    path.join(baseDir, clean, 'index.ts'),
    path.join(baseDir, reqRel),
  ];
  return candidates.find((p) => fs.existsSync(p) && fs.statSync(p).isFile()) || null;
}

function transpileTsForBrowser(filePath, rewriteSpecifiers = false) {
  let js = stripTypeScriptTypes(fs.readFileSync(filePath, 'utf8'), { mode: 'strip' });
  if (rewriteSpecifiers) {
    js = js
      .replaceAll("'@nativeview/host'", "'/host/index.js'")
      .replaceAll('"@nativeview/host"', '"/host/index.js"')
      .replaceAll("'../web/ts/http_hybrid.generated.ts'", "'/http/web/ts/http_hybrid.generated.js'")
      .replaceAll("'./router.ts'", "'/http/js/router.js'")
      .replaceAll("'./convert.ts'", "'/http/js/convert.js'");
  }
  return js;
}

const HARNESS_HTML = `<!doctype html>
<html>
<head><meta charset="utf-8"><title>NV HTTP v2 WASM Chrome Verification</title></head>
<body style="font-family:system-ui;background:#0f172a;color:#e2e8f0;padding:24px">
  <h1>NativeView HttpClient v2 (Chrome CDP)</h1>
  <pre id="status">running...</pre>
  <script type="module">
    import * as nv from '/host/index.js';
    import {
      HttpCachePolicy, HttpConflictPolicy, HttpCookieMode, HttpEngine, HttpMethod,
      HttpSchemePolicy, HttpSsrfPolicy, HttpTlsVersion, HttpTracePropagation,
      HttpTransferState, WebCredentialsMode, WebFetchMode, WebFetchPriority, loadHttpWasm,
    } from '/http/js/web.js';

    const ENC = new TextEncoder();
    const DEC = new TextDecoder();
    const baseReq = (r) => ({
      sessionId: 0n, customMethod: null, bodySource: null, connectTimeoutMs: 0, readTimeoutMs: 0,
      redirectPolicyOverride: null, cachePolicyOverride: null, webOptions: null, ...r,
    });
    const baseSession = (overrides) => ({
      engine: HttpEngine.Platform, ssrfPolicy: HttpSsrfPolicy.AllowAll, schemePolicy: HttpSchemePolicy.HttpAndHttps,
      tls: { minVersion: HttpTlsVersion.Tls12, maxVersion: HttpTlsVersion.Tls13, spkiSha256Pins: [], extraCaPem: [], clientIdentity: null },
      proxy: { tag: 'System' },
      cache: { policy: HttpCachePolicy.NoStore, memoryCapacityBytes: 0n, diskCapacityBytes: 0n, diskPath: null },
      cookies: { mode: HttpCookieMode.SharedWithWebView, storagePath: null },
      constraints: { allowsCellular: true, allowsExpensive: true, allowsConstrained: true, waitsForConnectivity: false },
      redirectPolicy: { tag: 'Follow', maxHops: 5 },
      defaultHeaders: [], userAgent: null, tracePropagation: HttpTracePropagation.Disabled, backgroundSessionId: null,
      ...overrides,
    });
    const hexToBytes = (hex) => Uint8Array.from({ length: hex.length / 2 }, (_, i) => parseInt(hex.slice(i * 2, i * 2 + 2), 16));

    window.__runHttpWasmV2Test = async (expectedRangeShaHex) => {
      const router = new nv.WasmServiceRouter();
      const loaded = await loadHttpWasm(fetch('/http.wasm'), router);
      const { client, transfers } = loaded;
      const origin = location.origin;

      try {
        const caps = client.capabilities();

        // 1. Session + WebFetchOptions + PerformanceResourceTiming metrics
        const sessionId = client.createSession(baseSession({ defaultHeaders: [{ name: 'X-Session-Tag', value: 'chrome-s1' }] }));
        const getResp = await client.sendWithSession(sessionId, baseReq({
          method: HttpMethod.Get, url: origin + '/api/hello',
          headers: [{ name: 'X-Caller', value: 'chrome-wasm-v2' }], body: new Uint8Array(0),
          timeoutMs: 5000, maxResponseBytes: 65536, followRedirects: true,
          webOptions: {
            credentials: WebCredentialsMode.SameOrigin, mode: WebFetchMode.Cors,
            referrerPolicy: 'no-referrer', integrity: null, priority: WebFetchPriority.High, keepalive: false,
          },
        }));
        const getBody = DEC.decode(getResp.body);
        client.closeSession(sessionId);

        let hardenedCode = null;
        try { client.createSession(baseSession({ engine: HttpEngine.HardenedRust, ssrfPolicy: HttpSsrfPolicy.BlockNonGlobal })); }
        catch (e) { hardenedCode = e.code ?? -1; }

        // Fetch filters manual redirects even on the page's own origin. Never retry with follow.
        const redir = baseReq({
          method: HttpMethod.Get, url: origin + '/api/redirect', headers: [], body: new Uint8Array(0),
          timeoutMs: 5000, maxResponseBytes: 512, followRedirects: true,
        });
        const redirectCode = await client.send(redir).then(() => null, (e) => e.code);
        const manualStatus = (await client.send({ ...redir, followRedirects: false })).status;
        const secure = client.createSession(baseSession({ schemePolicy: HttpSchemePolicy.HttpsOnly }));
        const schemeCode = await client.sendWithSession(secure, redir).then(() => null, (e) => e.code);
        client.closeSession(secure);

        // 2. Buffered POST echo
        const postResp = await client.send(baseReq({
          method: HttpMethod.Post, url: origin + '/api/echo',
          headers: [{ name: 'Content-Type', value: 'text/plain' }], body: ENC.encode('chrome-payload'),
          timeoutMs: 5000, maxResponseBytes: 65536, followRedirects: false,
        }));
        const postBody = DEC.decode(postResp.body);

        // 3. Zero-buffering FormData multipart upload
        const mpResp = await client.send(baseReq({
          method: HttpMethod.Post, url: origin + '/api/multipart', headers: [], body: new Uint8Array(0),
          bodySource: {
            tag: 'Multipart', boundary: null,
            parts: [
              { name: 'note', filename: null, contentType: null, headers: [], source: { tag: 'Bytes', value: ENC.encode('chrome-note') } },
              { name: 'file', filename: 'blob.bin', contentType: 'application/octet-stream', headers: [], source: { tag: 'Bytes', value: ENC.encode('BINARY-PAYLOAD') } },
            ],
          },
          timeoutMs: 5000, maxResponseBytes: 65536, followRedirects: false,
        }));
        const mpJson = JSON.parse(DEC.decode(mpResp.body));

        // 4. Credit-gated ReadableStream streaming (12-byte credit window)
        const streamAc = new AbortController();
        const streamChunks = [];
        let streamHead = null;
        let streamClosed = null;
        let streamId = 0n;
        const headPump = (async () => {
          for await (const ev of client.responseHead(streamAc.signal)) {
            if (ev.streamId === streamId) { streamHead = ev.head; break; }
          }
        })();
        const chunkPump = (async () => {
          for await (const ev of client.streamChunk(streamAc.signal)) {
            if (ev.streamId !== streamId) continue;
            streamChunks.push({ text: DEC.decode(ev.chunk), len: ev.chunk.byteLength, eof: ev.eof });
            if (!ev.eof) client.grantReadCredits(streamId, ev.chunk.byteLength);
            else break;
          }
        })();
        const closedPump = (async () => {
          for await (const ev of client.streamClosed(streamAc.signal)) {
            if (ev.streamId === streamId) { streamClosed = ev; break; }
          }
        })();
        streamId = client.openStream(0n, baseReq({
          method: HttpMethod.Get, url: origin + '/api/sse-stream', headers: [], body: new Uint8Array(0),
          timeoutMs: 5000, maxResponseBytes: 65536, followRedirects: true,
        }), 12);
        await Promise.all([headPump, chunkPump, closedPump]);
        streamAc.abort();

        // 5. Mid-stream cancellation without unhandled rejections
        const cancelAc = new AbortController();
        let cancelStreamId = 0n;
        let cancelClosedStatus = null;
        const cancelClosedPump = (async () => {
          for await (const ev of client.streamClosed(cancelAc.signal)) {
            if (ev.streamId === cancelStreamId) { cancelClosedStatus = ev.status; break; }
          }
        })();
        const cancelChunkPump = (async () => {
          for await (const ev of client.streamChunk(cancelAc.signal)) {
            if (ev.streamId === cancelStreamId && ev.chunk.byteLength > 0) { client.cancelStream(cancelStreamId); break; }
          }
        })();
        cancelStreamId = client.openStream(0n, baseReq({
          method: HttpMethod.Get, url: origin + '/api/infinite-stream', headers: [], body: new Uint8Array(0),
          timeoutMs: 5000, maxResponseBytes: 65536, followRedirects: true,
        }), 64);
        await Promise.all([cancelChunkPump, cancelClosedPump]);
        cancelAc.abort();

        // 6. AbortSignal cancellation of buffered send()
        const slowAc = new AbortController();
        setTimeout(() => slowAc.abort(), 40);
        let cancelCode = null;
        try {
          await client.send(baseReq({
            method: HttpMethod.Get, url: origin + '/api/slow', headers: [], body: new Uint8Array(0),
            timeoutMs: 5000, maxResponseBytes: 65536, followRedirects: false,
          }), { signal: slowAc.signal });
        } catch (e) { cancelCode = e.code ?? -1; }

        // 7. Lifecycle-safe sendBeacon (keepalive) + MAX_BEACON_BYTES rejection
        const beaconAccepted = client.sendBeacon(0n, baseReq({
          method: HttpMethod.Post, url: origin + '/api/beacon',
          headers: [{ name: 'X-Beacon-Tag', value: 'chrome-unload' }],
          body: ENC.encode('beacon-live-payload'), timeoutMs: 0, maxResponseBytes: 0, followRedirects: false,
        }));
        let beaconTooBigCode = null;
        try {
          client.sendBeacon(0n, baseReq({
            method: HttpMethod.Post, url: origin + '/api/beacon', headers: [],
            body: new Uint8Array(70_000), timeoutMs: 0, maxResponseBytes: 0, followRedirects: false,
          }));
        } catch (e) { beaconTooBigCode = e.code ?? -1; }

        // 8. Resumable download: Background fallback -> pause at 16 KiB -> Range + If-Range 206 -> SHA-256 verify
        const bg = client.createSession(baseSession({ backgroundSessionId: 'chrome-test' }));
        const dl1 = client.startDownload(bg, {
          transferId: 'chrome-dl-1', url: origin + '/api/range-file', method: HttpMethod.Get, headers: [],
          destPath: '/downloads/range.bin', conflictPolicy: HttpConflictPolicy.Overwrite, expectedSha256: null,
          mode: { tag: 'Background', value: { discretionary: false, earliestBeginUnixMs: null, requiresUnmetered: false, requiresCharging: false, notificationTitle: 'Chrome Test' } },
          constraints: null, timeoutMs: 10000,
        });
        for (let i = 0; i < 80; i += 1) {
          const cur = client.listTransfers(bg).find((t) => t.transferId === dl1);
          if (cur && cur.bytesTransferred >= 16384n) break;
          await new Promise((r) => setTimeout(r, 15));
        }
        const resumeToken = await client.pauseTransfer(dl1);
        const dl2 = client.resumeTransfer(bg, {
          transferId: 'chrome-dl-2', resumeToken, destPath: null, conflictPolicy: HttpConflictPolicy.Overwrite,
          expectedSha256: hexToBytes(expectedRangeShaHex), headers: [], mode: { tag: 'Foreground' },
          constraints: null, timeoutMs: 10000,
        });
        await transfers.waitForTransfer(dl2);
        const dl2Info = client.listTransfers(bg).find((t) => t.transferId === dl2);
        const dl2Bytes = transfers.getDownloadedBytes(dl2)?.byteLength ?? 0;

        const summary = {
          caps,
          getStatus: getResp.status,
          getBody,
          getServerHeader: getResp.headers.find((h) => h.name.toLowerCase() === 'x-test-server')?.value ?? null,
          getSessionHeader: getResp.headers.find((h) => h.name.toLowerCase() === 'x-seen-session')?.value ?? null,
          getRefererHeader: getResp.headers.find((h) => h.name.toLowerCase() === 'x-seen-referer')?.value ?? null,
          getMetricsPresent: getResp.metrics !== null,
          getDecodedBytes: Number(getResp.metrics?.responseDecodedBytes ?? 0n),
          hardenedCode,
          redirectCode, manualStatus, schemeCode,
          expectedDenied: nv.ModStatus.PermissionDenied,
          expectedIoError: nv.ModStatus.IoError,
          postStatus: postResp.status,
          postBody,
          mpJson,
          streamStatus: streamHead?.status ?? 0,
          streamMaxChunkLen: Math.max(...streamChunks.map((c) => c.len)),
          streamBody: streamChunks.map((c) => c.text).join(''),
          streamClosedStatus: streamClosed?.status ?? -99,
          streamClosedHasMetrics: streamClosed?.metrics !== null,
          cancelClosedStatus,
          cancelCode,
          beaconAccepted,
          beaconTooBigCode,
          resumeTokenLen: resumeToken?.byteLength ?? 0,
          dl2State: dl2Info?.state ?? -1,
          dl2Status: dl2Info?.statusCode ?? -1,
          dl2Bytes,
          expectedCancelled: nv.ModStatus.Cancelled,
          expectedInvalidArg: nv.ModStatus.InvalidArg,
          expectedUnsupported: nv.ModStatus.Unsupported,
          expectedCompleted: HttpTransferState.Completed,
        };
        document.getElementById('status').textContent = JSON.stringify(summary, null, 2);
        return summary;
      } finally {
        loaded.dispose();
      }
    };
    window.__harnessReady = true;
  </script>
</body>
</html>`;

function startBrowserHarnessServer() {
  return new Promise((resolve, reject) => {
    const beaconPayloads = [];
    const rangePayload = Buffer.alloc(64 * 1024);
    for (let i = 0; i < rangePayload.length; i += 1) rangePayload[i] = (i * 31 + 7) & 0xff;
    const rangeSha256Hex = crypto.createHash('sha256').update(rangePayload).digest('hex');
    const rangeEtag = '"chrome-range-v1"';
    const rangeStats = { fullHits: 0, partialHits: 0, redirects: 0, targets: 0 };

    const server = http.createServer((req, res) => {
      const url = new URL(req.url || '/', 'http://127.0.0.1');

      if (url.pathname === '/api/redirect') {
        rangeStats.redirects++;
        res.writeHead(302, { Location: '/api/target', 'Cache-Control': 'no-store' }).end();
        return;
      }
      if (url.pathname === '/api/target') {
        rangeStats.targets++;
        res.end();
        return;
      }
      if (url.pathname === '/api/hello') {
        res.writeHead(200, {
          'Content-Type': 'text/plain',
          'X-Test-Server': 'chrome-cdp-loopback',
          'X-Seen-Session': String(req.headers['x-session-tag'] || ''),
          'X-Seen-Referer': String(req.headers['referer'] || ''),
          'Timing-Allow-Origin': '*',
        });
        res.end('hello-from-chrome-http-server');
        return;
      }

      if (url.pathname === '/api/echo' && req.method === 'POST') {
        const chunks = [];
        req.on('data', (c) => chunks.push(c));
        req.on('end', () => {
          res.writeHead(200, { 'Content-Type': 'text/plain', 'Timing-Allow-Origin': '*' });
          res.end(`echo:${Buffer.concat(chunks).toString('utf8')}`);
        });
        return;
      }

      if (url.pathname === '/api/multipart' && req.method === 'POST') {
        const chunks = [];
        req.on('data', (c) => chunks.push(c));
        req.on('end', () => {
          const raw = Buffer.concat(chunks).toString('utf8');
          const ct = String(req.headers['content-type'] || '');
          res.writeHead(200, { 'Content-Type': 'application/json', 'Timing-Allow-Origin': '*' });
          res.end(JSON.stringify({
            hasMultipart: ct.startsWith('multipart/form-data; boundary='),
            hasNoteField: raw.includes('name="note"') && raw.includes('chrome-note'),
            hasBinFile: raw.includes('filename="blob.bin"') && raw.includes('BINARY-PAYLOAD'),
          }));
        });
        return;
      }

      if (url.pathname === '/api/sse-stream') {
        res.writeHead(200, { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-store', 'Timing-Allow-Origin': '*' });
        let idx = 1;
        const sendNext = () => {
          if (idx > 4) { res.end(); return; }
          res.write(`data: chunk-${idx}\n\n`);
          idx += 1;
          setTimeout(sendNext, 15);
        };
        sendNext();
        return;
      }

      if (url.pathname === '/api/infinite-stream') {
        res.writeHead(200, { 'Content-Type': 'text/plain', 'Cache-Control': 'no-store' });
        res.write('stream-open-');
        const iv = setInterval(() => { if (!res.writableEnded) res.write('tick-'); }, 40);
        req.on('close', () => clearInterval(iv));
        return;
      }

      if (url.pathname === '/api/beacon' && req.method === 'POST') {
        const chunks = [];
        req.on('data', (c) => chunks.push(c));
        req.on('end', () => {
          beaconPayloads.push({
            body: Buffer.concat(chunks).toString('utf8'),
            tag: String(req.headers['x-beacon-tag'] || ''),
          });
          res.writeHead(204);
          res.end();
        });
        return;
      }

      if (url.pathname === '/api/range-file') {
        const range = req.headers['range'];
        const ifRange = req.headers['if-range'];
        if (range && (!ifRange || ifRange === rangeEtag)) {
          const m = /^bytes=(\d+)-$/.exec(String(range));
          const start = m ? Number(m[1]) : 0;
          rangeStats.partialHits += 1;
          const tail = rangePayload.subarray(start);
          res.writeHead(206, {
            'Content-Type': 'application/octet-stream',
            ETag: rangeEtag,
            'Content-Range': `bytes ${start}-${rangePayload.length - 1}/${rangePayload.length}`,
            'Content-Length': String(tail.length),
            'Timing-Allow-Origin': '*',
          });
          res.end(tail);
          return;
        }
        rangeStats.fullHits += 1;
        res.writeHead(200, {
          'Content-Type': 'application/octet-stream',
          ETag: rangeEtag,
          'Content-Length': String(rangePayload.length),
          'Timing-Allow-Origin': '*',
        });
        // Flush first 16 KiB immediately, then pause before sending remainder so Chrome reliably pauses mid-flight.
        res.write(rangePayload.subarray(0, 16 * 1024));
        const hold = setTimeout(() => {
          if (!res.writableEnded && !res.destroyed) res.end(rangePayload.subarray(16 * 1024));
        }, 3_000);
        req.on('close', () => clearTimeout(hold));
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
        res.end(HARNESS_HTML);
        return;
      }

      if (url.pathname === '/http.wasm') {
        res.writeHead(200, { 'Content-Type': 'application/wasm', 'Cache-Control': 'no-store' });
        fs.createReadStream(HTTP_WASM).pipe(res);
        return;
      }

      if (url.pathname.startsWith('/http/web/js/')) {
        const file = path.join(HTTP_DIR, 'web/js', url.pathname.slice('/http/web/js/'.length));
        if (!fs.existsSync(file)) { res.writeHead(404); res.end('Not found'); return; }
        res.writeHead(200, { 'Content-Type': 'application/javascript; charset=utf-8' });
        res.end(fs.readFileSync(file, 'utf8'));
        return;
      }

      if (url.pathname === '/http/web/ts/http_hybrid.generated.js') {
        res.writeHead(200, { 'Content-Type': 'application/javascript; charset=utf-8' });
        res.end(transpileTsForBrowser(path.join(HTTP_DIR, 'web/ts/http_hybrid.generated.ts'), true));
        return;
      }

      if (url.pathname.startsWith('/http/js/')) {
        const file = resolveTsFile(path.join(HTTP_DIR, 'js'), url.pathname.slice('/http/js/'.length));
        if (!file) { res.writeHead(404); res.end('Not found'); return; }
        res.writeHead(200, { 'Content-Type': 'application/javascript; charset=utf-8' });
        res.end(transpileTsForBrowser(file, true));
        return;
      }

      if (url.pathname.startsWith('/host/')) {
        const file = resolveTsFile(HOST_TS_DIR, url.pathname.slice('/host/'.length));
        if (!file) { res.writeHead(404); res.end('Not found'); return; }
        res.writeHead(200, { 'Content-Type': 'application/javascript; charset=utf-8' });
        res.end(transpileTsForBrowser(file, false));
        return;
      }

      res.writeHead(404);
      res.end('Not found');
    });
    server.on('error', reject);
    server.listen(0, '127.0.0.1', () => {
      resolve({ server, port: server.address().port, beaconPayloads, rangeSha256Hex, rangeStats });
    });
  });
}

test('HttpClient v2 executes live Rust wasm32 streaming, backpressure, multipart, keepalive beacon, WebFetchOptions, and Range resume in real Chrome (CDP)', async (t) => {
  if (!fs.existsSync(HTTP_WASM)) {
    t.skip(`WASM module missing: ${HTTP_WASM}`);
    return;
  }
  let chromeBin;
  try { chromeBin = findChromeBinary(); } catch { t.skip('Chrome binary not available'); return; }

  const { server, port, beaconPayloads, rangeSha256Hex, rangeStats } = await startBrowserHarnessServer();
  let chrome;
  let cdp;
  const pageErrors = [];
  try {
    chrome = await launchHeadlessChrome(chromeBin);
    cdp = await connectFirstPage(chrome);
    cdp.on('Runtime.exceptionThrown', (p) =>
      pageErrors.push(p.exceptionDetails?.exception?.description || p.exceptionDetails?.text || 'exception'),
    );
    await cdp.send('Page.enable');
    await cdp.send('Runtime.enable');
    await cdp.send('Page.navigate', { url: `http://127.0.0.1:${port}/` });

    const deadline = Date.now() + 10_000;
    while (Date.now() < deadline) {
      if (await evalJs(cdp, 'Boolean(window.__harnessReady)')) break;
      await new Promise((r) => setTimeout(r, 50));
    }

    const result = await evalJs(cdp, `window.__runHttpWasmV2Test(${JSON.stringify(rangeSha256Hex)})`);
    assert.deepEqual(pageErrors, [], `unexpected browser exceptions: ${JSON.stringify(pageErrors)}`);

    assert.equal(result.caps.streamingResponse, true);
    assert.equal(result.caps.streamingRequest, true);
    assert.equal(result.caps.pauseResume, true);
    assert.equal(result.caps.transactionMetrics, true);
    assert.equal(result.caps.keepaliveBeacon, true);
    assert.equal(result.caps.hardenedSsrf, false);

    assert.equal(result.getStatus, 200);
    assert.equal(result.getBody, 'hello-from-chrome-http-server');
    assert.equal(result.getServerHeader, 'chrome-cdp-loopback');
    assert.equal(result.getSessionHeader, 'chrome-s1');
    assert.equal(result.getRefererHeader, '');
    assert.equal(result.getMetricsPresent, true);
    assert.equal(result.getDecodedBytes, 'hello-from-chrome-http-server'.length);
    assert.equal(result.hardenedCode, result.expectedUnsupported);

    assert.equal(result.redirectCode, result.expectedIoError);
    assert.equal(result.manualStatus, 302);
    assert.equal(result.schemeCode, result.expectedDenied);
    assert.equal(rangeStats.redirects, 2);
    assert.equal(rangeStats.targets, 0);
    assert.equal(result.postStatus, 200);
    assert.equal(result.postBody, 'echo:chrome-payload');

    assert.equal(result.mpJson.hasMultipart, true);
    assert.equal(result.mpJson.hasNoteField, true);
    assert.equal(result.mpJson.hasBinFile, true);

    assert.equal(result.streamStatus, 200);
    assert.ok(result.streamMaxChunkLen <= 12, `backpressure violated: max chunk ${result.streamMaxChunkLen} > 12`);
    assert.equal(result.streamBody, 'data: chunk-1\n\ndata: chunk-2\n\ndata: chunk-3\n\ndata: chunk-4\n\n');
    assert.equal(result.streamClosedStatus, 0);
    assert.equal(result.streamClosedHasMetrics, true);

    assert.equal(result.cancelClosedStatus, result.expectedCancelled);
    assert.equal(result.cancelCode, result.expectedCancelled);

    assert.equal(result.beaconAccepted, true);
    assert.equal(result.beaconTooBigCode, result.expectedInvalidArg);
    for (let i = 0; i < 30 && beaconPayloads.length === 0; i += 1) {
      await new Promise((r) => setTimeout(r, 20));
    }
    assert.equal(beaconPayloads.length, 1);
    assert.equal(beaconPayloads[0].body, 'beacon-live-payload');
    assert.equal(beaconPayloads[0].tag, 'chrome-unload');

    assert.ok(result.resumeTokenLen > 0);
    assert.equal(result.dl2State, result.expectedCompleted);
    assert.equal(result.dl2Status, 206);
    assert.equal(result.dl2Bytes, 64 * 1024);
    assert.equal(rangeStats.fullHits, 1);
    assert.equal(rangeStats.partialHits, 1);
  } finally {
    if (cdp) cdp.close();
    await stopChrome(chrome);
    server.close();
  }
});
