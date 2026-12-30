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
    navigator.serviceWorker.addEventListener('message', (e) => {
      if (typeof e.data === 'string') resolve(e.data);
    });
  });
  window.appWait = new Promise((resolve) => {
    navigator.serviceWorker.addEventListener('message', (e) => {
      if (e.data?.appWait) resolve(e.data);
    });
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
  const submitReport = (transferId, { path = '/target', upload = true, foreground = false,
      payload = transferId, timeoutMs = 0 } = {}) => {
    const common = { ...transfer, transferId, timeoutMs, url: new URL(path, location.origin).href,
      mode: foreground ? transfer.mode : backgroundMode };
    return upload ? client.startUpload(sid, {
      ...common, method: api.HttpMethod.Post, body: { tag: 'Bytes', value: new TextEncoder().encode(payload) },
    }) : client.startDownload(sid, {
      ...common, method: api.HttpMethod.Get, destPath: transferId + '.bin', expectedSha256: null,
    });
  };
  window.startReport = async (...args) => {
    const id = submitReport(...args);
    await normal.transfers.waitForTransfer(id);
    return reportInfo(id);
  };

  // Hold a real opening snapshot while the old request ends or a caller changes intent.
  window.stageRestore = async (action) => {
    const gate = Promise.withResolvers();
    const entered = Promise.withResolvers();
    if (action === 'repeat pause') {
      // Hold worker discovery for both the capabilities probe and session restore.
      const owner = await load({ serviceWorker: { getRegistration: () => gate.promise } });
      const sessionId = session({ backgroundSessionId: 'reports' }, owner);
      const id = owner.client.startDownload(sessionId, {
        ...transfer, transferId: 'stalled', mode: backgroundMode, url: location.origin + '/gate',
        method: api.HttpMethod.Get, destPath: 'stalled.bin', expectedSha256: null,
      });
      const first = await owner.client.pauseTransfer(id);
      const registration = await navigator.serviceWorker.ready;
      const [key] = await registration.backgroundFetch.getIds();
      gate.resolve(registration);
      await owner.transfers.syncBackgroundTransfers(sessionId);
      const second = await owner.client.pauseTransfer(id).then(text, failure);
      owner.client.cancelTransfer(id);
      return { key, first: text(first), second };
    }
    window.releaseRestore = gate.resolve;
    const proto = BackgroundFetchManager.prototype;
    const list = proto.getIds;
    proto.getIds = async function () {
      proto.getIds = list;
      const ids = await list.call(this);
      entered.resolve(ids);
      await gate.promise;
      return ids;
    };
    await openReports(false);
    const deadline = action === 'deadline' || action === 'late cancel';
    const download = action.endsWith('pause');
    const id = submitReport('stalled', { path: deadline ? '/other' : '/gate',
      timeoutMs: deadline ? 5 : 0, upload: !download, foreground: action === 'foreground pause' });
    const [key] = await entered.promise;
    if (deadline) {
      const timeout = await finishReport(id);
      if (action === 'late cancel') {
        gate.resolve();
        await normal.transfers.syncBackgroundTransfers(sid);
        await new Promise(resolve => setTimeout(resolve, 300));
        if (!await reportRegistered(key)) throw new Error('deadline aborted the conflicting registration');
      } else submitReport(id, { path: '/other' });
      cancelReport(id);
      gate.resolve();
      return { key, timeout };
    }
    if (download) {
      const pause = await client.pauseTransfer(id).then(() => null, failure);
      const before = reportInfo(id).state;
      cancelReport(id);
      gate.resolve();
      return { key, pause, before };
    }
    if (action === 'close') client.closeSession(sid);
    else cancelReport(id);
    return { key };
  };
  window.replaceStalled = async (reopen) => {
    if (reopen) await openReports(false);
    const next = startReport('stalled', { payload: 'v2' });
    if (!reopen) releaseRestore();
    await next;
    return finishReport('stalled');
  };
  window.bounded = async (work, ms = 2500) => {
    let timer;
    try {
      return await Promise.race([work, new Promise(resolve => { timer = setTimeout(() => resolve(null), ms); })]);
    } finally { clearTimeout(timer); }
  };
  window.cancelReport = (id) => client.cancelTransfer(id);
  window.reportUrls = () => client.listTransfers(sid).map((t) => t.url);
  window.busyTask = (ms = 200) => {
    const start = performance.now();
    while (performance.now() - start < ms) {}
  };
  window.cancelOnReload = async (replace) => {
    await openReports(false);
    const first = startReport('rotate', { path: replace ? '/gate' : '/other', payload: 'v1' });
    cancelReport('rotate');
    const next = replace && startReport('rotate', { path: '/target', payload: 'v2' });
    busyTask();
    await Promise.all([first, next]);
    await normal.transfers.syncBackgroundTransfers(sid);
    return finishReport('rotate');
  };
  window.busyRestore = async (id) => {
    // Start the server clock when Chrome has actually received get(), so the sweep
    // includes a reply before the page can even process its first registration.
    const proto = BackgroundFetchManager.prototype;
    const get = proto.get;
    proto.get = function (key) {
      proto.get = get;
      const pending = get.call(this, key);
      lookingUp(key);
      // Keep get() pending on the page through the 300 ms cross-tab abort.
      setTimeout(busyTask);
      busyTask(400);
      return pending;
    };
    await restoreReports();
    return await bounded(finishReport(id), 6000) ?? reportInfo(id);
  };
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
      const done = await bounded(finishReport('report-42'), 1500);
      return { attached, done, elapsed: performance.now() - start };
    } finally {
      sw.getRegistration = get;
      gate.resolve();
    }
  };
  window.restartAfterEnd = async (reason) => {
    const id = 'ended';
    const entered = Promise.withResolvers();
    const { backgroundFetch } = await navigator.serviceWorker.ready;
    let outcome;
    let first;
    if (reason === 'refused') {
      // Chrome refuses the next delegation in a page that already submitted one.
      const owner = await startReport('owner', { path: '/held' });
      if (!owner.delegated) throw new Error('no active Chrome delegation');
      const proto = BackgroundFetchManager.prototype;
      const submit = proto.fetch;
      proto.fetch = function (...args) {
        proto.fetch = submit;
        const pending = submit.apply(this, args);
        entered.resolve();
        return pending.catch((error) => { outcome = 'refused'; throw error; });
      };
      first = startReport(id, { payload: 'v1' });
    } else {
      // Stop inside the real response read, after Chrome removed the active registration.
      const read = Response.prototype.arrayBuffer;
      Response.prototype.arrayBuffer = function () {
        Response.prototype.arrayBuffer = read;
        entered.resolve();
        return read.call(this);
      };
      first = startReport(id, { upload: false });
    }
    await entered.promise;
    if (reason !== 'refused') {
      const reg = normal.transfers.transfers.get(id).bgReg;
      const abort = reg.abort.bind(reg);
      reg.abort = async () => {
        const aborted = await abort();
        if (aborted || await backgroundFetch.get(reg.id)) return aborted;
        outcome = reason;
        // Chrome returns false here. Also exercise a rejected abort on the same retired record.
        if (reason === 'reject') throw new DOMException('registration gone', 'InvalidStateError');
        return aborted;
      };
    }
    cancelReport(id);
    const replacement = startReport(id, { payload: 'v2' });
    await Promise.all([first, replacement]);
    const done = await finishReport(id);
    if (reason === 'refused') cancelReport('owner');
    return { outcome, done };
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
  // An app can keep the event alive independently of NativeView's worker.
  for (const type of ['backgroundfetchfail', 'backgroundfetchabort']) {
    addEventListener(type, (event) => {
      if (event.registration.id.includes('app-wait')) {
        event.waitUntil(new Promise((resolve) => setTimeout(resolve, 1500)));
        event.waitUntil(clients.matchAll({ includeUncontrolled: true }).then((pages) => {
          for (const page of pages) page.postMessage({ appWait: type, reason: event.registration.failureReason });
        }));
      }
    });
  }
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

/** Answer independently of the reloaded page's busy main thread. */
export async function busyReload({ cdp, run }, id, delay, finish) {
  const { promise } = cdp.waitForEvent('Runtime.bindingCalled', ({ name }) => name === 'lookingUp');
  const duringLookup = async () => {
    await promise;
    if (delay) await new Promise((resolve) => setTimeout(resolve, delay));
    await finish();
  };
  const [done] = await Promise.all([run(`busyRestore('${id}')`), duringLookup()]);
  return done;
}
