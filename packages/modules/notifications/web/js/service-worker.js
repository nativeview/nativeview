// @ts-check
/**
 * Drop-in Service Worker for `nativeview-notifications-web`: serve this file from your origin
 * (by default as `/nv-notifications-sw.js`, the path `registerPush` registers when no worker
 * exists), or pull it into an existing worker with `importScripts('/nv-notifications-sw.js')`.
 * It is a self-contained classic script without dependencies.
 *
 * - `push`: parses the JSON (or plain-text) payload, relays it to open pages as `push_received`,
 *   and shows it unless it is data-only (`silent` or no `title`) or the foreground policy hides
 *   banners while a page is visible;
 * - `notificationclick`: closes the notification, focuses an open window (or opens `url`; actions
 *   with `foreground: false` do neither), and relays the click (with `actionId` / `actionIndex`)
 *   to that window only, keeping it in a handoff until the page's host claims or acknowledges it
 *   so a tab opened by the click (cold launch) still sees it;
 * - `notificationclose`: relays `dismissed` to open pages;
 * - `pushsubscriptionchange`: re-subscribes when needed and relays the new subscription.
 *
 * Every relay is an envelope `{ nv: CHANNEL, boot, seq, type, ... }`; broadcasts go out on both
 * `BroadcastChannel(CHANNEL)` and `Client.postMessage`, and the page de-duplicates by `(boot, seq)`
 * (protocol: `sw_bridge.js`, which repeats `CHANNEL` and the `type` strings).
 */

/**
 * The subset of the Service Worker global scope this script uses (the type checker sees the DOM
 * lib, which has no `ServiceWorkerGlobalScope`).
 * @typedef {{
 *   id: string, url: string, focused?: boolean, visibilityState?: string,
 *   postMessage(msg: unknown): void, focus?(): Promise<Client>,
 * }} Client
 * @typedef {{ waitUntil(p: Promise<unknown>): void }} Extendable
 * @typedef {Extendable & { data: { json(): unknown, text(): string } | null }} PushEvt
 * @typedef {Extendable & { notification: Notification, action: string }} NotificationEvt
 * @typedef {Extendable & { newSubscription?: PushSubscription | null, oldSubscription?: PushSubscription | null }} SubscriptionEvt
 * @typedef {Extendable & { data: any, source: Client | null }} MessageEvt
 * @typedef {{
 *   registration: ServiceWorkerRegistration,
 *   clients: {
 *     matchAll(o: { type: 'window', includeUncontrolled: boolean }): Promise<Client[]>,
 *     openWindow(url: string): Promise<Client | null>,
 *   },
 *   navigator: { setAppBadge?: (n?: number) => Promise<void>, clearAppBadge?: () => Promise<void> },
 *   addEventListener(type: string, fn: (ev: any) => void): void,
 * }} WorkerScope
 */

(() => {
  const CHANNEL = 'nv.notifications.v2';
  const EVENT_CLICKED = 1;
  const EVENT_DISMISSED = 2;
  /** How long an unclaimed click stays in the handoff (and keeps this worker alive). */
  const HANDOFF_TTL_MS = 30_000;
  const HANDOFF_CAPACITY = 16;

  const sw = /** @type {WorkerScope} */ (/** @type {unknown} */ (self));
  const boot = `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
  let seq = 0;
  const channel = typeof BroadcastChannel === 'function' ? new BroadcastChannel(CHANNEL) : null;
  /** Foreground policy last sent by a page (`setForegroundPresentation`). */
  let foreground = { showBanner: true, playSound: true, updateBadge: true, addToList: true };
  /** @type {{ msg: { boot: string, seq: number }, release: () => void }[]} */
  const handoff = [];

  /**
   * @param {string} type
   * @param {Record<string, unknown>} payload
   */
  const envelope = (type, payload) => ({ nv: CHANNEL, boot, seq: (seq += 1), type, ...payload });

  const windows = () => sw.clients.matchAll({ type: 'window', includeUncontrolled: true });

  /** @param {Record<string, unknown>} msg */
  const broadcast = async (msg) => {
    channel?.postMessage(msg);
    for (const client of await windows()) client.postMessage(msg);
  };

  /** @param {ArrayBuffer | null} buf */
  const b64url = (buf) => {
    if (!buf) return null;
    let raw = '';
    for (const b of new Uint8Array(buf)) raw += String.fromCharCode(b);
    return btoa(raw).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  };

  /** @param {PushSubscription | null} sub */
  const subscriptionWire = (sub) =>
    sub ? { endpoint: sub.endpoint, p256dh: b64url(sub.getKey('p256dh')), auth: b64url(sub.getKey('auth')) } : null;

  /**
   * `{ key, value }` entries from an array of entries or a plain object.
   * @param {unknown} raw
   */
  const dataEntries = (raw) => {
    /** @type {[unknown, unknown][]} */
    const pairs = Array.isArray(raw) ? raw.map((e) => [e?.key, e?.value]) : raw && typeof raw === 'object' ? Object.entries(raw) : [];
    return pairs
      .filter(([k]) => typeof k === 'string' && k.length > 0)
      .map(([key, v]) => ({ key, value: typeof v === 'string' ? v : v == null ? '' : JSON.stringify(v) }));
  };

  /** @param {unknown} v */
  const str = (v) => (typeof v === 'string' && v.length > 0 ? v : null);

  /**
   * A push payload: JSON `{ id, title, body, url, silent, data, actions, image, icon, badge }`
   * (or `{ notification: {...}, data }`), else the text as `body`.
   * @param {PushEvt['data']} data
   */
  const parsePush = (data) => {
    /** @type {any} */
    let p = {};
    if (data) {
      try {
        p = data.json();
      } catch {
        p = { body: data.text() };
      }
    }
    if (p === null || typeof p !== 'object') p = { body: String(p) };
    const n = p.notification && typeof p.notification === 'object' ? { ...p, ...p.notification } : p;
    /** @type {{ action: string, title: string }[]} */
    const actions = Array.isArray(n.actions)
      ? n.actions
          .map((/** @type {any} */ a) => ({ action: str(a?.id) ?? str(a?.action), title: str(a?.label) ?? str(a?.title) }))
          .filter((/** @type {any} */ a) => a.action && a.title)
      : [];
    return {
      id: str(n.id) ?? str(n.tag) ?? `push-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`,
      title: str(n.title),
      body: str(n.body),
      url: str(n.url),
      image: str(n.image),
      icon: str(n.icon),
      badge: Number.isInteger(n.badge) && n.badge >= 0 ? n.badge : null,
      silent: n.silent === true || str(n.title) === null,
      data: dataEntries(n.data),
      actions,
    };
  };

  /** Whether a page is visible (the app is in the foreground), as the page host judges it. */
  const pageVisible = async () => (await windows()).some((c) => c.visibilityState === 'visible');

  /** Whether the page's policy hides foreground banners while a page is visible. */
  const hiddenByForeground = async () => !foreground.showBanner && !foreground.addToList && (await pageVisible());

  /** @param {number} count */
  const applyBadge = (count) => {
    const nav = sw.navigator;
    const op = count > 0 ? nav.setAppBadge?.(count) : nav.clearAppBadge?.();
    return Promise.resolve(op).catch(() => {});
  };

  /** @param {PushEvt} event */
  const onPush = async (event) => {
    const p = parsePush(event.data);
    const message = { id: p.id, title: p.title, body: p.body, url: p.url, silent: p.silent, data: p.data, receivedUnixMs: Date.now() };
    await broadcast(envelope('push', { message }));
    if (p.badge !== null) await applyBadge(p.badge);
    if (p.silent || p.title === null || (await hiddenByForeground())) return;
    const maxActions = /** @type {{ maxActions?: number }} */ (Notification).maxActions ?? p.actions.length;
    /** @type {NotificationOptions & { actions?: { action: string, title: string }[], image?: string }} */
    const options = {
      body: p.body ?? '',
      tag: p.id,
      silent: !foreground.playSound && (await pageVisible()),
      data: { nvId: p.id, nvUrl: p.url, nvData: p.data, nvActions: p.actions.map((a) => a.action), nvRemote: true },
      actions: p.actions.slice(0, maxActions),
    };
    if (p.image) options.image = p.image;
    if (p.icon) options.icon = p.icon;
    await sw.registration.showNotification(p.title, options);
  };

  /**
   * The window a click lands in: the focused one, a visible one, any open one, else (for
   * foreground activations) a new window at `url` resolved against the scope (foreign origins and
   * schemes open the scope). Background actions never focus or open a window.
   * @param {string | null} url
   * @param {boolean} foregroundActivation
   * @returns {Promise<Client | null>}
   */
  const focusOrOpen = async (url, foregroundActivation) => {
    const list = await windows();
    const target = list.find((c) => c.focused) ?? list.find((c) => c.visibilityState === 'visible') ?? list[0];
    if (!foregroundActivation) return target ?? null;
    if (target) {
      try {
        return (await target.focus?.()) ?? target;
      } catch {
        return target;
      }
    }
    const scope = sw.registration.scope;
    let href = scope;
    try {
      const resolved = new URL(url ?? scope, scope);
      if (resolved.origin === new URL(scope).origin) href = resolved.href;
    } catch {
      // Keep the scope for unparsable deep links (custom schemes are routed in-app).
    }
    try {
      return await sw.clients.openWindow(href);
    } catch {
      return null;
    }
  };

  /**
   * Keeps `msg` until a page claims / acknowledges it or `HANDOFF_TTL_MS` passes.
   * @param {{ boot: string, seq: number }} msg
   */
  const holdForHandoff = (msg) => {
    if (handoff.length >= HANDOFF_CAPACITY) handoff[0]?.release();
    /** @type {() => void} */
    let release = () => {};
    const released = new Promise((resolve) => {
      const timer = setTimeout(() => release(), HANDOFF_TTL_MS);
      release = () => {
        clearTimeout(timer);
        const i = handoff.indexOf(entry);
        if (i >= 0) handoff.splice(i, 1);
        resolve(undefined);
      };
    });
    const entry = { msg, release };
    handoff.push(entry);
    return released;
  };

  /** @param {NotificationEvt} event */
  const onClick = async (event) => {
    const { notification, action } = event;
    /** @type {any} */
    const d = notification.data ?? {};
    const actionIds = Array.isArray(d.nvActions) ? d.nvActions : [];
    const index = action ? actionIds.indexOf(action) : -1;
    const record = {
      kind: EVENT_CLICKED,
      id: d.nvId ?? notification.tag,
      actionId: action || null,
      actionIndex: index >= 0 ? index : null,
      url: d.nvUrl ?? null,
      data: d.nvData ?? [],
      isRemote: d.nvRemote === true,
    };
    const background = Array.isArray(d.nvBackground) && action !== '' && d.nvBackground.includes(action);
    const msg = envelope('event', { record });
    const held = holdForHandoff(msg);
    // Only the window the click lands in gets it (every tab acting on one tap would repeat it).
    const client = await focusOrOpen(record.url, !background);
    client?.postMessage(msg);
    await held;
  };

  /** @param {NotificationEvt} event */
  const onClose = (event) => {
    /** @type {any} */
    const d = event.notification.data ?? {};
    const record = { kind: EVENT_DISMISSED, id: d.nvId ?? event.notification.tag, isRemote: d.nvRemote === true };
    return broadcast(envelope('event', { record }));
  };

  /** @param {SubscriptionEvt} event */
  const onSubscriptionChange = async (event) => {
    let sub = event.newSubscription ?? null;
    const key = event.oldSubscription?.options?.applicationServerKey;
    if (!sub && key) {
      try {
        sub = await sw.registration.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: key });
      } catch {
        sub = null;
      }
    }
    sub ??= await sw.registration.pushManager.getSubscription();
    await broadcast(envelope('subscription', { subscription: subscriptionWire(sub) }));
  };

  /** @param {MessageEvt} event */
  const onMessage = (event) => {
    const m = event.data;
    if (!m || m.nv !== CHANNEL) return;
    if (m.type === 'policy' && m.policy && typeof m.policy === 'object') {
      foreground = {
        showBanner: m.policy.showBanner !== false,
        playSound: m.policy.playSound !== false,
        updateBadge: m.policy.updateBadge !== false,
        addToList: m.policy.addToList !== false,
      };
    } else if (m.type === 'claim') {
      const items = handoff.map((e) => e.msg);
      for (const entry of [...handoff]) entry.release();
      event.source?.postMessage({ nv: CHANNEL, type: 'handoff', items });
    } else if (m.type === 'ack') {
      const entry = handoff.find((e) => e.msg.boot === m.boot && e.msg.seq === m.seq);
      entry?.release();
    }
  };

  sw.addEventListener('push', (/** @type {PushEvt} */ event) => event.waitUntil(onPush(event)));
  sw.addEventListener('notificationclick', (/** @type {NotificationEvt} */ event) => {
    event.notification.close();
    event.waitUntil(onClick(event));
  });
  sw.addEventListener('notificationclose', (/** @type {NotificationEvt} */ event) => event.waitUntil(onClose(event)));
  sw.addEventListener('pushsubscriptionchange', (/** @type {SubscriptionEvt} */ event) =>
    event.waitUntil(onSubscriptionChange(event)),
  );
  sw.addEventListener('message', onMessage);
})();
