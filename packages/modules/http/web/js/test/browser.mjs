import { BrowserTransferManager } from '../transfer.js';
import { installBackgroundFetch } from '../sw.js';

/** Dispatch a terminal browser event and expose the lifetime promised by the real handler. */
export function worker() {
  const scope = new EventTarget();
  installBackgroundFetch(scope);
  return (registration, outcome = 'success') => {
    let lifetime;
    scope.dispatchEvent(Object.assign(new Event('backgroundfetch' + outcome), {
      registration,
      waitUntil(promise) { lifetime = promise; },
    }));
    return lifetime;
  };
}

export function replaceBrowserProperty(t, key, get) {
  const descriptor = Object.getOwnPropertyDescriptor(navigator, key);
  Object.defineProperty(navigator, key, { configurable: true, get });
  t.after(() => {
    if (descriptor) Object.defineProperty(navigator, key, descriptor);
    else delete navigator[key];
  });
}

const url = 'https://a.test/file';
const background = () => ({ tag: 'Background', value: {} });

/** What the browser hands out for a background fetch. It ends when a test says so. */
export function registration(id, { total = 7, answer = () => new Response('content'), downloaded = 0, result = '' } = {}) {
  const listeners = [];
  return {
    id,
    downloaded,
    downloadTotal: total,
    result,
    failureReason: '',
    aborted: false,
    matchAll: async () => [{ responseReady: Promise.resolve(answer()) }],
    addEventListener(type, fn) {
      if (type === 'progress') listeners.push(fn);
    },
    emit(bytes, outcome = '', failureReason = '') {
      Object.assign(this, { downloaded: bytes, result: outcome, failureReason });
      if (outcome) this.ended?.();
      for (const fn of listeners) fn();
    },
    forget() {
      listeners.length = 0;
    },
    async abort() {
      Object.assign(this, { aborted: true, result: 'failure', failureReason: 'aborted' });
      this.ended?.();
      return true;
    },
  };
}

/** The part of the browser that outlives its pages: registrations and their IDs. */
export function browser(options = () => ({})) {
  const regs = new Map();
  const calls = [];
  const opened = [];
  const backgroundFetch = {
    async fetch(id, requests, init) {
      calls.push({ id, requests, init });
      if (regs.get(id)?.result === '') throw new TypeError('There already is a registration for the given id');
      const reg = registration(id, options(calls.length - 1));
      reg.ended = () => { if (regs.get(id) === reg) regs.delete(id); };
      regs.set(id, reg);
      opened.push(reg);
      return reg;
    },
    get: async (id) => regs.get(id),
    getIds: async () => [...regs.keys()],
  };
  return {
    regs,
    calls,
    /** Registrations in the order in which they were opened. */
    opened,
    backgroundFetch,
    /** Ends every page: nobody listens to the registrations any more. */
    closePages() {
      for (const reg of regs.values()) reg.forget();
    },
    /** Opens a page. Transfers of the background session `app` come back in it. */
    page(session = {}, more = {}) {
      const states = [];
      const progress = [];
      const manager = new BrowserTransferManager({
        serviceWorker: { getRegistration: async () => ({ active: {}, backgroundFetch }) },
        onState: (event) => states.push(event),
        onProgress: (event) => progress.push(event),
        ...more,
      });
      manager.openSession(1n, { omitCredentials: false, backgroundId: 'app', ...session });
      const info = (id) => manager.listTransfers(1n).find((t) => t.transferId === id);
      const download = (transferId, extra = {}) =>
        manager.startDownload(1n, { transferId, url, destPath: transferId + '.bin', mode: background(), ...extra });
      return { manager, states, progress, info, download };
    },
  };
}
