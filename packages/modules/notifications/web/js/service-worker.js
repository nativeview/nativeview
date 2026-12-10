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
 *   with `foreground: false` do neither), and relays the click (with `actionId` / `actionIndex` /
 *   `foreground`, or a `replied` event with the text Chromium reports for a `type: 'text'` action) to that
 *   window only, keeping it in a handoff until the page's host claims or acknowledges it so a tab
 *   opened by the click (cold launch) still sees it;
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
 * @typedef {Notification & { actions?: readonly { action: string, type?: string }[] }} ShownNotification
 * @typedef {Extendable & { notification: ShownNotification, action: string, reply?: string | null }} NotificationEvt
 * @typedef {Extendable & { newSubscription?: PushSubscription | null, oldSubscription?: PushSubscription | null }} SubscriptionEvt
 * @typedef {Extendable & { data: any, source: Client | null }} MessageEvt
 * @typedef {{
 *   registration: ServiceWorkerRegistration,
 *   clients: {
 *     matchAll(o: { type: 'window', includeUncontrolled: boolean }): Promise<Client[]>,
 *     openWindow(url: string): Promise<Client | null>,
 *   },
 *   navigator: { setAppBadge?: (n?: number) => Promise<void>, clearAppBadge?: () => Promise<void> },
 *   caches?: CacheStorage,
 *   addEventListener(type: string, fn: (ev: any) => void): void,
 * }} WorkerScope
 */

(() => {
  const CHANNEL = 'nv.notifications.v2';
  const EVENT_CLICKED = 1;
  const EVENT_DISMISSED = 2;
  const EVENT_REPLIED = 3;
  /** How long an unclaimed click stays in the handoff (and keeps this worker alive). */
  const HANDOFF_TTL_MS = 30_000;
  const HANDOFF_CAPACITY = 16;
  /** How long a claim waits for clicks whose target window is still being focused / opened. */
  const CLAIM_WAIT_MS = 5_000;
  /** `NvNotificationsPolicy.maxNotificationActions` / `maxNotificationIdBytes` (no imports here). */
  const MAX_ACTIONS = 4;
  const MAX_ID_BYTES = 128;
  /** Where the foreground policy survives worker restarts (Cache Storage, when available). */
  const POLICY_CACHE = CHANNEL;
  const POLICY_KEY = '/__nv-notifications/foreground-policy';
  const BAD_ID = /[\s\u0000-\u001F\u007F-\u009F\u061C\u00AD\u034F\u180E\u200B-\u200F\u2028-\u202E\u2060\u2066-\u2069\uFEFF]/u;

  const sw = /** @type {WorkerScope} */ (/** @type {unknown} */ (self));
  const boot = `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
  let seq = 0;
  const channel = typeof BroadcastChannel === 'function' ? new BroadcastChannel(CHANNEL) : null;
  /** Foreground policy last sent by a page (`setForegroundPresentation`), persisted. */
  let foreground = { showBanner: true, playSound: true, updateBadge: true, addToList: true };
  /** Set once a page sent a policy, so a slower restore never overwrites it. */
  let foregroundFromPage = false;
  /** @type {Promise<void> | null} */
  let foregroundRestored = null;
  /**
   * Unclaimed clicks; `target` is the id of the window the click landed in (`null`: none, any
   * page may claim it; `undefined`: still focusing / opening).
   * @type {{ msg: { boot: string, seq: number }, target: string | null | undefined, targeted: Promise<void>, setTarget: (id: string | null) => void, release: () => void }[]}
   */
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

  /** @param {number} ms */
  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

  /**
   * A notification id usable as a tag and accepted by the page contract, else `null`.
   * @param {unknown} v
   */
  const idOf = (v) => {
    const s = str(v);
    return s && !BAD_ID.test(s) && new TextEncoder().encode(s).length <= MAX_ID_BYTES ? s : null;
  };

  /**
   * An image / icon URL the worker may load: `https:`, or `http:` on the worker's own origin.
   * @param {unknown} v
   */
  const mediaUrl = (v) => {
    const s = str(v);
    if (!s) return null;
    try {
      const url = new URL(s, sw.registration.scope);
      const local = url.protocol === 'http:' && url.origin === new URL(sw.registration.scope).origin;
      return url.protocol === 'https:' || local ? url.href : null;
    } catch {
      return null;
    }
  };

  /** @param {any} raw */
  const policyOf = (raw) => ({
    showBanner: raw?.showBanner !== false,
    playSound: raw?.playSound !== false,
    updateBadge: raw?.updateBadge !== false,
    addToList: raw?.addToList !== false,
  });

  /** Loads the persisted foreground policy once per worker start. */
  const restoreForeground = () =>
    (foregroundRestored ??= (async () => {
      try {
        const res = await (await sw.caches?.open(POLICY_CACHE))?.match(POLICY_KEY);
        if (res && !foregroundFromPage) foreground = policyOf(await res.json());
      } catch {
        // No Cache Storage (or a corrupt entry): the default policy applies.
      }
    })());

  const persistForeground = async () => {
    try {
      const cache = await sw.caches?.open(POLICY_CACHE);
      await cache?.put(POLICY_KEY, new Response(JSON.stringify(foreground), { headers: { 'content-type': 'application/json' } }));
    } catch {
      // Best effort: the policy still applies until this worker stops.
    }
  };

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
    const actions = [];
    for (const a of Array.isArray(n.actions) ? n.actions : []) {
      const action = idOf(a?.id) ?? idOf(a?.action);
      const title = str(a?.label) ?? str(a?.title);
      if (action && title && actions.length < MAX_ACTIONS && !actions.some((x) => x.action === action)) actions.push({ action, title });
    }
    return {
      id: idOf(n.id) ?? idOf(n.tag) ?? `push-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`,
      title: str(n.title),
      body: str(n.body),
      url: str(n.url),
      image: mediaUrl(n.image),
      icon: mediaUrl(n.icon),
      badge: Number.isInteger(n.badge) && n.badge >= 0 ? n.badge : null,
      silent: n.silent === true || str(n.title) === null,
      data: dataEntries(n.data),
      actions,
    };
  };

  /** Whether a page is visible (the app is in the foreground), as the page host judges it. */
  const pageVisible = async () => (await windows()).some((c) => c.visibilityState === 'visible');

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
    await restoreForeground();
    const visible = await pageVisible();
    // The page's foreground policy applies while a page is visible, as on the page itself.
    if (p.badge !== null && (foreground.updateBadge || !visible)) await applyBadge(p.badge);
    if (p.silent || p.title === null || (visible && !foreground.showBanner && !foreground.addToList)) return;
    const browserMax = typeof Notification === 'undefined' ? undefined : /** @type {{ maxActions?: number }} */ (Notification).maxActions;
    /** @type {NotificationOptions & { actions?: { action: string, title: string }[], image?: string }} */
    const options = {
      body: p.body ?? '',
      tag: p.id,
      silent: visible && !foreground.playSound,
      data: { nvId: p.id, nvUrl: p.url, nvData: p.data, nvActions: p.actions.map((a) => a.action), nvRemote: true },
      actions: p.actions.slice(0, browserMax ?? MAX_ACTIONS),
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
      // Only same-origin http(s) pages: `blob:` / `data:` URLs can carry a foreign origin's content.
      const resolved = new URL(url ?? scope, scope);
      const web = resolved.protocol === 'https:' || resolved.protocol === 'http:';
      if (web && resolved.origin === new URL(scope).origin) href = resolved.href;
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
    /** @type {(id: string | null) => void} */
    let setTarget = () => {};
    const released = new Promise((resolve) => {
      const timer = setTimeout(() => release(), HANDOFF_TTL_MS);
      release = () => {
        clearTimeout(timer);
        const i = handoff.indexOf(entry);
        if (i >= 0) handoff.splice(i, 1);
        resolve(undefined);
      };
    });
    /** @type {Promise<void>} */
    const targeted = new Promise((resolve) => {
      setTarget = (id) => {
        entry.target = id;
        resolve();
      };
    });
    /** @type {(typeof handoff)[number]} */
    const entry = { msg, target: undefined, targeted, setTarget, release };
    handoff.push(entry);
    return { released, setTarget };
  };

  /**
   * Hands `source` the clicks meant for it (its own window, or none in particular), after clicks
   * still focusing / opening a window settle.
   * @param {Client | null} source
   */
  const claim = async (source) => {
    const pending = handoff.filter((e) => e.target === undefined).map((e) => e.targeted);
    if (pending.length > 0) await Promise.race([Promise.all(pending), sleep(CLAIM_WAIT_MS)]);
    const mine = handoff.filter((e) => e.target === null || (source !== null && e.target === source.id));
    for (const entry of mine) entry.release();
    source?.postMessage({ nv: CHANNEL, type: 'handoff', items: mine.map((e) => e.msg) });
  };

  /** @param {NotificationEvt} event */
  const onClick = async (event) => {
    const { notification, action } = event;
    /** @type {any} */
    const d = notification.data ?? {};
    const actionIds = Array.isArray(d.nvActions) ? d.nvActions : [];
    const index = action ? actionIds.indexOf(action) : -1;
    // Chromium answers a `type: 'text'` action with the typed text (`NotificationEvent.reply`); it
    // reports `reply: ''` for every other click, so only text actions count as replies. The page
    // records its text actions in `data` (browsers need not echo the non-standard `type` back).
    const textAction =
      action !== '' &&
      ((Array.isArray(d.nvTextActions) && d.nvTextActions.includes(action)) ||
        (notification.actions ?? []).some((a) => a.action === action && a.type === 'text'));
    const reply = textAction && typeof event.reply === 'string' ? event.reply : null;
    const background = Array.isArray(d.nvBackground) && action !== '' && d.nvBackground.includes(action);
    const record = {
      kind: reply === null ? EVENT_CLICKED : EVENT_REPLIED,
      id: d.nvId ?? notification.tag,
      actionId: action || null,
      actionIndex: index >= 0 ? index : null,
      replyText: reply,
      url: d.nvUrl ?? null,
      data: d.nvData ?? [],
      isRemote: d.nvRemote === true,
      foreground: !background,
    };
    const msg = envelope('event', { record });
    const held = holdForHandoff(msg);
    // Only the window the click lands in gets it (every tab acting on one tap would repeat it).
    const client = await focusOrOpen(record.url, !background);
    held.setTarget(client?.id ?? null);
    client?.postMessage(msg);
    await held.released;
  };

  /** @param {NotificationEvt} event */
  const onClose = (event) => {
    /** @type {any} */
    const d = event.notification.data ?? {};
    const record = { kind: EVENT_DISMISSED, id: d.nvId ?? event.notification.tag, isRemote: d.nvRemote === true, foreground: false };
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
      foreground = policyOf(m.policy);
      foregroundFromPage = true;
      event.waitUntil(persistForeground());
    } else if (m.type === 'claim') {
      event.waitUntil(claim(event.source));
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
