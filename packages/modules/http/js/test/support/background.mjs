/** Background Fetch scenarios in the shared WASM client page. */
export const backgroundScenarios = `
  const backgroundMode = { tag: 'Background', value: {} };
  const ready = async () => {
    await navigator.serviceWorker.register('/worker.js', { type: 'module' });
    await navigator.serviceWorker.ready;
    if (!await normal.transfers.resolveBackgroundFetch()) throw new Error('Background Fetch unavailable');
  };
  window.restrictedUpload = async (url) => {
    await ready();
    const sid = session({ backgroundSessionId: 'restricted', schemePolicy: api.HttpSchemePolicy.HttpsOnly });
    const id = client.startUpload(sid, {
      ...transfer, timeoutMs: 0, transferId: null, url, method: api.HttpMethod.Post, mode: backgroundMode,
      headers: [{ name: 'X-Api-Key', value: 'private' }],
      body: { tag: 'Bytes', value: new TextEncoder().encode('payload') },
    });
    const done = await outcome(id);
    return { ...done, handedOff: !!normal.transfers.transfers.get(id).bgReg };
  };

  window.reportAborted = new Promise((resolve) => {
    navigator.serviceWorker.addEventListener('message', (e) => resolve(e.data), { once: true });
  });
  window.report = async (cancel) => {
    await ready();
    const { backgroundFetch } = await navigator.serviceWorker.ready;
    const sid = session({ backgroundSessionId: 'reports' });
    const found = client.listTransfers(sid).map((t) => t.transferId);
    const id = client.startUpload(sid, {
      ...transfer, transferId: 'report-42', url: location.origin + '/held', method: api.HttpMethod.Post,
      mode: backgroundMode, timeoutMs: 0, body: { tag: 'Bytes', value: new TextEncoder().encode('report') },
    });
    if (cancel === 'now') client.cancelTransfer(id);
    await normal.transfers.waitForTransfer(id);
    const [active] = await backgroundFetch.getIds();
    if (cancel === 'attached') client.cancelTransfer(id);
    return { found, id, active, state: client.listTransfers(sid)[0].state };
  };
  window.reportRegistered = async (id) => !!await (await navigator.serviceWorker.ready).backgroundFetch.get(id);

  window.timedDownload = async () => {
    await ready();
    const sid = session({ backgroundSessionId: 'timed' });
    const id = client.startDownload(sid, {
      ...transfer, timeoutMs: 300, method: api.HttpMethod.Get, mode: backgroundMode,
      url: location.origin + '/held', destPath: 'stalled.bin', expectedSha256: null,
    });
    const done = await outcome(id);
    return { ...done, registered: await (await navigator.serviceWorker.ready).backgroundFetch.getIds() };
  };

  window.autoDownload = async (destPath) => {
    await ready();
    const sid = session({ backgroundSessionId: 'auto' });
    const { transfers } = normal;
    await transfers.syncBackgroundTransfers(sid);
    const found = client.listTransfers(sid).map((t) => t.transferId);
    const id = client.startDownload(sid, {
      ...transfer, timeoutMs: 0, transferId: null, method: api.HttpMethod.Get, mode: backgroundMode,
      url: location.origin + '/held', destPath, expectedSha256: null,
    });
    await transfers.waitForTransfer(id);
    const files = client.listTransfers(sid).map((t) => [t.transferId, t.destPath]);
    return { found, id, files, handedOff: !!transfers.transfers.get(id).bgReg };
  };

  window.background = async (transferId, url = null, digest = null, headers = []) => {
    await ready();
    const { transfers } = normal;
    transfers.openSession(77n, { omitCredentials: false, backgroundId: 'app' });
    const { backgroundFetch } = await navigator.serviceWorker.ready;
    const plans = (await backgroundFetch.getIds()).map((id) => decodeFetchId('app', id));
    const active = await transfers.syncBackgroundTransfers(77n);
    const found = active.filter((t) => transfers.transfers.get(t.transferId).bgReg).map((t) => ({
      id: t.transferId, url: t.url, destPath: t.destPath,
      checksum: Array.from(plans.find((plan) => plan.transferId === t.transferId).expectedSha256 ?? []),
    }));
    if (url) transfers.startDownload(77n, { transferId, url, headers, destPath: transferId + '.bin', expectedSha256: digest && Uint8Array.from(digest), mode: backgroundMode });
    await transfers.waitForTransfer(transferId);
    if (transfers.transfers.get(transferId).bgReg) return { found, isInBackground: true };
    return { found, isInBackground: false, done: await outcome(transferId) };
  };

  let sid;
  window.openReports = async (install = true) => {
    if (install) await ready();
    sid = session({ backgroundSessionId: 'reports' });
  };
  const reportInfo = (id) => {
    const { state, statusCode, errorMessage } = client.listTransfers(sid).find((t) => t.transferId === id);
    const bytes = normal.transfers.getDownloadedBytes(id);
    return { state, statusCode, errorMessage, body: bytes && text(bytes),
      delegated: !!normal.transfers.transfers.get(id).bgReg };
  };
  window.startReport = async (transferId, { path = '/target', upload = true, foreground = false,
      payload = transferId, timeoutMs = 0 } = {}) => {
    const common = { ...transfer, transferId, timeoutMs, url: location.origin + path,
      mode: foreground ? transfer.mode : backgroundMode };
    const id = upload ? client.startUpload(sid, {
      ...common, method: api.HttpMethod.Post, body: { tag: 'Bytes', value: new TextEncoder().encode(payload) },
    }) : client.startDownload(sid, {
      ...common, method: api.HttpMethod.Get, destPath: transferId + '.bin', expectedSha256: null,
    });
    await normal.transfers.waitForTransfer(id);
    return reportInfo(id);
  };
  window.cancelReport = (id) => client.cancelTransfer(id);
  window.reportUrls = () => client.listTransfers(sid).map((t) => t.url);
  window.restoreReports = async () => {
    await openReports(false);
    await normal.transfers.syncBackgroundTransfers(sid);
    return reportUrls();
  };
  window.restartWithDeadline = async (delayed) => {
    const gate = Promise.withResolvers();
    const sw = navigator.serviceWorker;
    const get = sw.getRegistration.bind(sw);
    if (delayed) sw.getRegistration = async () => { await gate.promise; return get(); };
    try {
      await openReports(false);
      const start = performance.now();
      const attached = await startReport('report-42', { path: '/held', timeoutMs: 300 });
      const done = await Promise.race([finishReport('report-42'), new Promise((resolve) => setTimeout(resolve, 1500))]);
      return { attached, done, elapsed: performance.now() - start };
    } finally {
      sw.getRegistration = get;
      gate.resolve();
    }
  };
  window.finishReport = async (id) => {
    const terminal = [api.HttpTransferState.Completed, api.HttpTransferState.Failed, api.HttpTransferState.Cancelled];
    const listening = new AbortController();
    try {
      if (!terminal.includes(reportInfo(id).state)) {
        for await (const { event } of client.transferState(listening.signal)) {
          if (event.transferId === id && terminal.includes(event.state)) break;
        }
      }
      return reportInfo(id);
    } finally { listening.abort(); }
  };
`;

/** Observe the lifetime passed by the real handler, including when Chrome restarted the worker. */
const observeWorker = `
  addEventListener('backgroundfetchsuccess', (event) => {
    if (!event.registration.id.includes('/gate')) return;
    const start = performance.now();
    const wait = event.waitUntil.bind(event);
    event.waitUntil = (promise) => wait(promise.then(() => {
      const elapsed = performance.now() - start;
      return fetch('/retention?ms=' + elapsed);
    }));
  });
`;

export const denyLocks = `navigator.locks.request = async () => { throw new DOMException('blocked', 'SecurityError'); };`;

/** Serve the documented worker and the test probes that run alongside it. */
export function serveWorker(url, res, retention) {
  const script = (source) => res.writeHead(200, { 'Content-Type': 'text/javascript' }).end(source);
  switch (url.pathname) {
    case '/installing.js':
      return script("addEventListener('install', (event) => event.waitUntil(new Promise(() => {})));");
    case '/observe.js':
      return script(observeWorker);
    case '/retention':
      retention.resolve(Number(url.searchParams.get('ms')));
      return res.writeHead(204).end();
    case '/worker.js':
      return script(`
        import '/observe.js';
        import '/http/js/test/worker.js';
        ${url.searchParams.has('denied') ? denyLocks : ''}
        addEventListener('fetch', () => {});
        addEventListener('backgroundfetchabort', (event) => {
          event.waitUntil(clients.matchAll({ includeUncontrolled: true }).then((pages) => {
            for (const page of pages) page.postMessage(event.registration.id);
          }));
        });
      `);
  }
}

/** Release the server's response from Node while this target's main thread is blocked. */
export async function blockReader({ cdp, run }, response) {
  const { promise } = cdp.waitForEvent('Runtime.bindingCalled', ({ name }) => name === 'reading');
  const busy = run(`(() => {
    const start = performance.now();
    reading('busy');
    while (performance.now() - start < 500) {}
    return performance.now() - start;
  })()`);
  await promise;
  response.end('ok');
  return busy;
}
