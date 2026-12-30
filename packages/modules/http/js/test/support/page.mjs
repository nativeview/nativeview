import { backgroundScenarios } from './background.mjs';

export const PAGE = `<!doctype html><meta charset="utf-8"><title>HttpClient in Chrome</title><script type="module">
  import * as api from '/http/js/web.js';
  import { decodeFetchId } from '/http/web/js/plan.js';
  const load = (options) => api.loadHttpWasm(fetch('/http.wasm'), null, undefined, options);
  const [normal, navigatorFirst] = await Promise.all([load({}), load({ preferNavigatorBeacon: true })]);
  const { client } = normal;
  const text = (bytes) => new TextDecoder().decode(bytes);
  const request = ({ body = '', web = null, ...options }) => ({
    method: api.HttpMethod.Get, headers: [], body: new TextEncoder().encode(body), bodySource: null, followRedirects: true,
    timeoutMs: 5000, connectTimeoutMs: 0, readTimeoutMs: 0, maxResponseBytes: 0, sessionId: 0n, customMethod: null,
    redirectPolicyOverride: null, cachePolicyOverride: null,
    webOptions: web && { credentials: 0, mode: 0, referrerPolicy: null, integrity: null, priority: 0, keepalive: false, ...web },
    ...options,
  });
  const session = (options, { client } = normal) => options === null ? 0n : client.createSession({
    engine: api.HttpEngine.Platform, ssrfPolicy: api.HttpSsrfPolicy.AllowAll, schemePolicy: api.HttpSchemePolicy.HttpAndHttps,
    tls: { minVersion: api.HttpTlsVersion.Tls12, maxVersion: api.HttpTlsVersion.Tls13, spkiSha256Pins: [], extraCaPem: [], clientIdentity: null },
    proxy: { tag: 'System' },
    cache: { policy: api.HttpCachePolicy.UseProtocol, memoryCapacityBytes: 0n, diskCapacityBytes: 0n, diskPath: null },
    cookies: { mode: api.HttpCookieMode.SharedWithWebView, storagePath: null },
    constraints: { allowsCellular: true, allowsExpensive: true, allowsConstrained: true, waitsForConnectivity: false },
    redirectPolicy: { tag: 'Follow', maxHops: 5 }, defaultHeaders: [], userAgent: null,
    tracePropagation: api.HttpTracePropagation.Disabled, backgroundSessionId: null, ...options,
  });
  const failure = (error) => { if (error.code === undefined) throw error; return { code: error.code }; };

  window.tracing = { tracePropagation: api.HttpTracePropagation.W3cTraceContext };
  window.send = (options, own = null) => client.sendWithSession(session(own), request(options)).then(
    ({ status, body, finalUrl, headers }) => ({ status, body: text(body), finalUrl, headers: headers.length }), failure);

  window.stream = async (options, own = null) => {
    const listening = new AbortController();
    const seen = { status: null, body: '', finalUrl: null };
    let id;
    const reading = [
      (async () => { for await (const e of client.responseHead(listening.signal)) if (e.streamId === id) Object.assign(seen, { status: e.head.status, finalUrl: e.head.finalUrl, headers: e.head.headers.length }); })(),
      (async () => { for await (const e of client.streamChunk(listening.signal)) if (e.streamId === id) seen.body += text(e.chunk); })(),
    ].map((loop) => loop.catch(() => {}));
    const closed = (async () => { for await (const e of client.streamClosed(listening.signal)) if (e.streamId === id) return e.status; })();
    try { id = client.openStream(session(own), request(options), 65536); } catch (error) { listening.abort(); return failure(error); }
    const status = await closed;
    listening.abort();
    await Promise.all(reading);
    return status === 0 ? seen : { code: status };
  };

  window.push = (options) => {
    try {
      const id = client.openStream(0n, request({ ...options, method: api.HttpMethod.Post, bodySource: { tag: 'Stream' } }), 65536);
      client.cancelStream(id);
      return { opened: true };
    } catch (error) { return failure(error); }
  };

  window.beacon = (options, own = null, first = false) => {
    const target = first ? navigatorFirst : normal;
    try { return target.client.sendBeacon(session(own, target), request({ method: api.HttpMethod.Post, ...options })); } catch (error) { return failure(error); }
  };

  const transfer = { transferId: 'one', headers: [], conflictPolicy: api.HttpConflictPolicy.Overwrite, constraints: null, timeoutMs: 5000, mode: { tag: 'Foreground' } };
  const outcome = async (id, { transfers } = normal) => {
    await transfers.waitForTransfer(id);
    const { state, statusCode, errorMessage } = transfers.transfers.get(id).info;
    const bytes = transfers.getDownloadedBytes(id);
    return { state, statusCode, errorMessage, body: bytes && text(bytes) };
  };
  window.download = (url, own = null) => outcome(client.startDownload(session(own), { ...transfer, transferId: null, url, method: api.HttpMethod.Get, destPath: 'f', expectedSha256: null }));
  window.upload = (url, own = null) => outcome(client.startUpload(session(own), { ...transfer, transferId: null, url, method: api.HttpMethod.Post, body: { tag: 'Bytes', value: new Uint8Array([1]) } }));

  ${backgroundScenarios}
  window.__harnessReady = true;
</script>`;
