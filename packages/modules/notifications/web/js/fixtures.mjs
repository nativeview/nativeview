// Browser stand-ins shared by the notifications host `node:test` suites: the `Notification`
// constructor, a Service Worker container / registration / push manager, an in-memory
// `BroadcastChannel` hub, and `service-worker.js` loaded against them so page and worker exchange
// real protocol messages (every hop is `structuredClone`d and asynchronous, like the browser).
import { readFileSync } from 'node:fs';

import { createNotificationsHost } from './host.js';

const status = { Unsupported: -2, PermissionDenied: -3, InvalidArg: -4, NotFound: -5, Cancelled: -6, IoError: -7 };
// Mirrors `nativeview_hybrid_web::marshal`'s runtime (`DOM_STATUS` name mapping).
const DOM_STATUS = {
  NotAllowedError: 'PermissionDenied',
  SecurityError: 'PermissionDenied',
  NotFoundError: 'NotFound',
  TypeError: 'InvalidArg',
  NotSupportedError: 'Unsupported',
  AbortError: 'Cancelled',
};
const fail = (code, message) => Object.assign(new Error(message), { code });
export const rt = Object.freeze({
  ...status,
  fail,
  fromDomError: (err, fallback) => fail(status[DOM_STATUS[err?.name]] ?? fallback, `${err?.name}: ${err?.message}`),
  utf8ByteLen: (s) => new TextEncoder().encode(s).byteLength,
});

export const hasCode = (code) => (err) => err.code === code;

/** Lets queued microtasks and zero-delay hops (message delivery) run. */
export const settle = async (rounds = 8) => {
  for (let i = 0; i < rounds; i += 1) await new Promise((resolve) => setImmediate(resolve));
};

const restorers = [];
const hosts = [];

/** Overrides `globalThis[name]` until `restoreGlobals()`. */
export function setGlobal(name, value) {
  const original = Object.getOwnPropertyDescriptor(globalThis, name);
  restorers.push(() => {
    if (original) Object.defineProperty(globalThis, name, original);
    else delete globalThis[name];
  });
  Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
}

/** Disposes every host from `makeHost` and restores overridden globals (call in `afterEach`). */
export function cleanup() {
  for (const host of hosts.splice(0)) host.dispose();
  for (const restore of restorers.splice(0).reverse()) restore();
}

export function makeHost(events) {
  const host = createNotificationsHost(events, rt);
  hosts.push(host);
  return host;
}

export function capturingEvents(pushed) {
  return {
    clicked: (event) => pushed.push(['clicked', event]),
    dismissed: (id) => pushed.push(['dismissed', id]),
    pushTokenChanged: (registration) => pushed.push(['pushTokenChanged', registration]),
    pushReceived: (message) => pushed.push(['pushReceived', message]),
  };
}

export function installStubNotification(initialPermission = 'default', { callbackOnly = false, maxActions, throwOnConstruct = false } = {}) {
  const created = [];
  class StubNotification {
    static permission = initialPermission;
    static nextPermission = 'granted';
    static maxActions = maxActions;
    static requestPermission(cb) {
      if (callbackOnly) {
        StubNotification.permission = StubNotification.nextPermission;
        if (typeof cb === 'function') cb(StubNotification.permission);
        return undefined;
      }
      return Promise.resolve().then(() => {
        StubNotification.permission = StubNotification.nextPermission;
        return StubNotification.permission;
      });
    }
    constructor(title, options) {
      if (throwOnConstruct) throw new TypeError("Failed to construct 'Notification': Illegal constructor.");
      this.title = title;
      this.options = options;
      this.closed = false;
      this.onclick = null;
      this.onclose = null;
      this.onerror = null;
      created.push(this);
    }
    close() {
      this.closed = true;
      // Match WHATWG Notifications spec: programmatic `close()` dispatches `onclose` if attached.
      this.onclose?.();
    }
  }
  setGlobal('Notification', StubNotification);
  return { StubNotification, created };
}

export function sampleReq(id, overrides = {}) {
  return {
    id,
    title: 'Build done',
    body: 'All tests passed',
    subtitle: 'CI',
    tag: 'ci-builds',
    urgency: 1,
    silent: false,
    badge: null,
    url: null,
    channelId: null,
    trigger: null,
    actions: [],
    attachments: [],
    data: [],
    live: null,
    ...overrides,
  };
}

export function action(id, label = id, overrides = {}) {
  return { id, label, kind: 0, destructive: false, foreground: true, inputPlaceholder: null, submitLabel: null, ...overrides };
}

export function eventRecord(kind, id, overrides = {}) {
  return { kind, id, actionId: null, actionIndex: null, replyText: null, url: null, data: [], isRemote: false, foreground: kind !== 2, ...overrides };
}

/** In-memory `BroadcastChannel`: delivers a clone to every other open instance of the name. */
export function installBroadcastHub() {
  const open = new Set();
  class HubChannel {
    constructor(name) {
      this.name = name;
      this.listeners = new Set();
      open.add(this);
    }
    addEventListener(type, fn) {
      if (type === 'message') this.listeners.add(fn);
    }
    removeEventListener(type, fn) {
      if (type === 'message') this.listeners.delete(fn);
    }
    postMessage(data) {
      if (!open.has(this)) throw new Error('InvalidStateError: channel closed');
      const clone = structuredClone(data);
      for (const peer of open) {
        if (peer !== this && peer.name === this.name) {
          setImmediate(() => open.has(peer) && peer.listeners.forEach((fn) => fn({ data: clone })));
        }
      }
    }
    close() {
      open.delete(this);
    }
  }
  setGlobal('BroadcastChannel', HubChannel);
  return { open, HubChannel };
}

class SwNotification {
  constructor(title, options) {
    Object.assign(this, structuredClone(options));
    this.title = title;
    this.closed = false;
  }
  close() {
    this.closed = true;
  }
}

/** Stand-in `PushSubscription` with deterministic endpoint and keys. */
class FakeSubscription {
  constructor(manager, applicationServerKey, n) {
    this.manager = manager;
    this.endpoint = `https://push.example.test/send/${n}`;
    this.options = { userVisibleOnly: true, applicationServerKey: new Uint8Array(applicationServerKey).buffer };
    this.keys = { p256dh: new Uint8Array([0x04, 0xfb, 0xff, 0x3e, n]).buffer, auth: new Uint8Array([0xfa, 0xce, n]).buffer };
  }
  getKey(name) {
    return this.keys[name] ?? null;
  }
  async unsubscribe() {
    if (this.manager.current === this) this.manager.current = null;
    this.manager.unsubscribed.push(this.endpoint);
    return true;
  }
}

class FakePushManager {
  constructor() {
    this.current = null;
    this.calls = [];
    this.unsubscribed = [];
    this.failWith = null;
    this.count = 0;
  }
  async getSubscription() {
    return this.current;
  }
  async subscribe(options) {
    this.calls.push(options);
    if (this.failWith) throw this.failWith;
    this.count += 1;
    this.current = new FakeSubscription(this, options.applicationServerKey, this.count);
    return this.current;
  }
}

/** Page <-> worker wiring: one registration, its page container, and window clients. */
export function installServiceWorker({
  active = true,
  scope = 'https://app.example.test/',
  controller = true,
  scriptURL = new URL('/nv-notifications-sw.js', scope).href,
} = {}) {
  const page = new EventTarget();
  const location = new URL(scope);
  setGlobal('location', location);
  const notifications = [];
  /** Delivers `msg` to the page's `navigator.serviceWorker` `message` listeners (async clone). */
  const queued = [];
  const toPage = (msg, source = workerHandle) => {
    const data = structuredClone(msg);
    const deliver = () => page.dispatchEvent(Object.assign(new Event('message'), {
      data, origin: location.origin, source,
    }));
    if (container.started) setImmediate(deliver);
    else queued.push(deliver);
  };
  const pageClient = { id: 'client-1', url: scope, focused: true, visibilityState: 'visible', focusCalls: 0 };
  pageClient.postMessage = toPage;
  pageClient.focus = async () => {
    pageClient.focusCalls += 1;
    return pageClient;
  };
  const env = {
    page,
    pageClient,
    windowClients: [pageClient],
    opened: [],
    openWindowResult: 'client',
    notifications,
    worker: null,
    registered: [],
    registrationOptions: [],
    pageMessagesToWorker: [],
  };
  const workerHandle = {
    state: 'activated',
    scriptURL,
    postMessage(msg) {
      env.pageMessagesToWorker.push(structuredClone(msg));
      env.worker?.dispatch('message', { data: structuredClone(msg), source: pageClient });
    },
    addEventListener() {},
    removeEventListener() {},
  };
  const registration = {
    scope,
    active: active ? workerHandle : null,
    installing: null,
    waiting: null,
    pushManager: new FakePushManager(),
    async showNotification(title, options) {
      if (env.showError) throw env.showError;
      for (const n of notifications) if (n.tag === options.tag) n.closed = true;
      notifications.push(new SwNotification(title, options));
    },
    async getNotifications(filter) {
      return notifications.filter((n) => !n.closed && (!filter?.tag || n.tag === filter.tag));
    },
  };
  env.registration = registration;
  env.workerHandle = workerHandle;
  let resolveReady;
  const ready = new Promise((resolve) => {
    resolveReady = resolve;
  });
  if (active) resolveReady(registration);
  const container = Object.assign(page, {
    controller: controller && active ? workerHandle : null,
    ready,
    started: 0,
    startMessages() {
      container.started += 1;
      for (const deliver of queued.splice(0)) setImmediate(deliver);
    },
    async getRegistration() {
      return env.hasRegistration === false ? undefined : registration;
    },
    async register(path, options) {
      env.registered.push(path);
      env.registrationOptions.push(options);
      if (env.registerError) throw env.registerError;
      env.hasRegistration = true;
      workerHandle.scriptURL = new URL(path, scope).href;
      if (!registration.active) {
        const listeners = new Set();
        const installing = {
          state: 'installing',
          scriptURL: workerHandle.scriptURL,
          addEventListener: (type, fn) => listeners.add(fn),
          removeEventListener: (type, fn) => listeners.delete(fn),
        };
        registration.installing = installing;
        setImmediate(() => {
          if (env.failInstall) {
            installing.state = 'redundant';
            registration.installing = null;
            listeners.forEach((fn) => fn());
            return;
          }
          installing.state = 'activated';
          registration.installing = null;
          registration.active = workerHandle;
          listeners.forEach((fn) => fn());
          resolveReady(registration);
        });
      }
      return registration;
    },
  });
  env.activate = () => {
    registration.active = workerHandle;
    resolveReady(registration);
  };
  env.container = container;
  const nav = { serviceWorker: container };
  setGlobal('navigator', nav);
  env.navigator = nav;
  return env;
}

const SW_SOURCE = readFileSync(new URL('./service-worker.js', import.meta.url), 'utf8');

/**
 * Runs `service-worker.js` against `env` (from `installServiceWorker`) with its globals passed in,
 * returning `dispatch(type, event)` which resolves once every `waitUntil` promise settles.
 */
export function loadServiceWorker(env, { maxActions = 2, caches } = {}) {
  const handlers = new Map();
  const badge = [];
  const scope = {
    location: new URL(env.workerHandle.scriptURL),
    registration: env.registration,
    clients: {
      matchAll: async () => [...env.windowClients],
      openWindow: async (url) => {
        env.opened.push(url);
        // The opened window is the page whose host claims later: same client id, and its
        // `message` events reach the page container (lost while nothing listens yet).
        // An external URL can open successfully without yielding a same-origin WindowClient.
        if (env.openWindowResult !== 'client' || new URL(url).origin !== scope.location.origin) return null;
        env.windowClients.push(env.pageClient);
        return env.pageClient;
      },
    },
    navigator: {
      setAppBadge: async (n) => badge.push(n),
      clearAppBadge: async () => badge.push(0),
    },
    caches,
    addEventListener: (type, fn) => {
      if (!handlers.has(type)) handlers.set(type, []);
      handlers.get(type).push(fn);
    },
  };
  // Timers stay unref'd so a held handoff never keeps the test process alive.
  const unrefTimeout = (fn, ms) => {
    const t = setTimeout(fn, ms);
    t.unref?.();
    return t;
  };
  const run = new Function('self', 'Notification', 'setTimeout', SW_SOURCE);
  run(scope, maxActions === null ? {} : { maxActions }, unrefTimeout);
  const worker = {
    badge,
    handlers,
    dispatch(type, init = {}) {
      const pending = [];
      const event = { ...init, waitUntil: (p) => pending.push(p) };
      for (const fn of handlers.get(type) ?? []) fn(event);
      return Promise.all(pending);
    },
    /** Dispatches without awaiting the worker's `waitUntil` (a click handoff may stay held). */
    fire(type, init = {}) {
      const pending = [];
      const event = { ...init, waitUntil: (p) => pending.push(p) };
      for (const fn of handlers.get(type) ?? []) fn(event);
      return pending;
    },
  };
  env.worker = worker;
  return worker;
}

/** A push event payload as `PushMessageData`. */
export function pushData(payload) {
  const text = typeof payload === 'string' ? payload : JSON.stringify(payload);
  return {
    json: () => JSON.parse(text),
    text: () => text,
  };
}

/** In-memory `CacheStorage` (shared across worker restarts when passed to each load). */
export function fakeCaches() {
  const stores = new Map();
  return {
    stores,
    async open(name) {
      if (!stores.has(name)) stores.set(name, new Map());
      const store = stores.get(name);
      return {
        async match(key) {
          const body = store.get(String(key));
          return body === undefined ? undefined : new Response(body);
        },
        async put(key, res) {
          store.set(String(key), await res.text());
        },
      };
    },
  };
}

export const visibleNotifications = (env) => env.notifications.filter((n) => !n.closed);

/** Page + worker + host wired together, the worker already active and adopted. */
export async function connected({ permission = 'granted', maxActions = 2, sw = {}, worker = {}, events } = {}) {
  const hub = installBroadcastHub();
  const notif = installStubNotification(permission, { maxActions });
  const env = installServiceWorker(sw);
  const w = loadServiceWorker(env, { maxActions, ...worker });
  const pushed = [];
  const host = makeHost(events ?? capturingEvents(pushed));
  await settle();
  return { hub, notif, env, worker: w, host, pushed };
}
