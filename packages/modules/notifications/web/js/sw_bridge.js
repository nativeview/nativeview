// @ts-check
/**
 * Page side of the Service Worker protocol shared with `service-worker.js` (which is a
 * self-contained classic script and repeats `CHANNEL` and the message `type` strings).
 *
 * Worker -> page envelopes `{ nv: CHANNEL, boot, seq, type, ... }` arrive on both
 * `BroadcastChannel(CHANNEL)` and `navigator.serviceWorker` `message`; `(boot, seq)` names each
 * envelope uniquely per worker lifetime, so a bounded seen-set drops the second copy and any
 * replay from the cold-launch handoff:
 * - `event`: `{ record }` (notification click / action / reply / dismiss), a click or reply
 *   acknowledged with `ack`;
 * - `push`: `{ message }` (inbound push payload);
 * - `subscription`: `{ subscription }` (rotated push subscription or `null`);
 * - `message.notification.navigate`: `{ url, replace }` only from the active worker, never broadcast or replayed;
 * - `handoff`: `{ items }` (unacknowledged clicks, the reply to `claim`).
 *
 * Page -> worker: `claim` (on attach), `ack` `{ boot, seq }`, and `policy` `{ policy }`.
 * Everything a worker sends is untrusted input: it is re-bounded here with the shared policy caps.
 */

import { NvNotificationsPolicy } from './nv_notifications_policy.generated.js';
import { bodyText, boundedData, isIdentifier, isValidUri, replyTextOf, singleLine } from './validate.js';

/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationEventRecord} NotificationEventRecord */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationEventKind} NotificationEventKind */
/** @typedef {import('../ts/notifications_hybrid.generated.js').PushMessageRecord} PushMessageRecord */
/** @typedef {import('../ts/notifications_hybrid.generated.js').ForegroundPresentation} ForegroundPresentation */
/** @typedef {{ endpoint: string, p256dh: string | null, auth: string | null }} SubscriptionWire */

export const CHANNEL = 'nv.notifications.v2';

const EVENT_CLICKED = /** @type {NotificationEventKind} */ (1);
const EVENT_DISMISSED = /** @type {NotificationEventKind} */ (2);
const EVENT_REPLIED = /** @type {NotificationEventKind} */ (3);

const SEEN_CAPACITY = 4 * NvNotificationsPolicy.maxNotificationPendingEvents;
const NAVIGATE = 'message.notification.navigate';
// A page can host several services, but has one browser history.
const handledNavigations = new WeakSet();

/**
 * Independently bound worker links at the page boundary. Only the installed worker URL can
 * authorize another origin. Keep relative links intact for the framework's notification router.
 * @param {unknown} raw
 * @param {ServiceWorker | null} [worker]
 */
function linkOf(raw, worker) {
  if (!isValidUri(raw, NvNotificationsPolicy.maxNotificationUrlBytes) || raw.includes('\\')) return null;
  if (/^https?:(?!\/\/[^/])|^(?:\/|%2f){2}|%(?:0[\da-f]|1[\da-f]|7f|5c)/i.test(raw)) return null;
  try {
    const url = new URL(raw, globalThis.location.origin);
    if (url.href.length > NvNotificationsPolicy.maxNotificationUrlBytes) return null;
    if (url.username || url.password || (url.protocol !== 'https:' && url.protocol !== 'http:')) return null;
    if (url.origin === globalThis.location.origin) return raw;
    if (worker && url.protocol === 'https:' && new URL(worker.scriptURL).searchParams.getAll('nvNavigateOrigin').includes(url.origin)) return raw;
  } catch {
    // Invalid URL or no page context.
  }
  return null;
}

/**
 * Allow a client router to consume the request. Otherwise notify same-origin SPA listeners
 * without discarding the just-delivered click, and use browser navigation for external origins.
 * @param {any} msg
 * @param {ServiceWorker} worker
 */
function navigate(msg, worker) {
  const url = linkOf(msg.url, worker);
  if (typeof window === 'undefined' || !url || typeof msg.replace !== 'boolean') return;
  const target = new URL(url, location.origin);
  if (target.href !== url || location.href === url) return;
  const detail = { url, replace: msg.replace };
  if (!window.dispatchEvent(new CustomEvent(NAVIGATE, { detail, cancelable: true }))) return;
  if (target.origin === location.origin && globalThis.history) {
    // A worker navigation has no router entry yet. A stale entry id makes the router ignore this arrival.
    if (msg.replace) history.replaceState(null, '', url);
    else history.pushState(null, '', url);
    window.dispatchEvent(new PopStateEvent('popstate', { state: null }));
  } else if (msg.replace) location.replace(url);
  else location.assign(url);
}

/**
 * A worker-sent event record, or `null` when malformed (invalid ids drop the record).
 * @param {any} raw
 * @param {ServiceWorker | null} [worker]
 * @returns {NotificationEventRecord | null}
 */
export function eventRecordOf(raw, worker) {
  if (raw === null || typeof raw !== 'object') return null;
  const { kind } = raw;
  if (!isIdentifier(raw.id, NvNotificationsPolicy.maxNotificationIdBytes) || (kind !== EVENT_CLICKED && kind !== EVENT_DISMISSED && kind !== EVENT_REPLIED)) {
    return null;
  }
  const clicked = kind !== EVENT_DISMISSED;
  const actionId = clicked && isIdentifier(raw.actionId, NvNotificationsPolicy.maxNotificationActionIdBytes) ? raw.actionId : null;
  // A reply answers one action; its text is untrusted OS input, cut to the shared reply cap.
  const replyText = kind === EVENT_REPLIED && actionId !== null ? replyTextOf(raw.replyText) : null;
  if (kind === EVENT_REPLIED && replyText === null) return null;
  const index = raw.actionIndex;
  // An older cached worker omits `foreground`: default to the app-opening activation, as every host does.
  const actionForeground = raw.foreground === undefined || raw.foreground === true;
  return {
    kind,
    id: raw.id,
    actionId,
    actionIndex: actionId !== null && Number.isInteger(index) && index >= 0 && index < NvNotificationsPolicy.maxNotificationActions ? index : null,
    replyText,
    url: clicked ? linkOf(raw.url, worker) : null,
    data: clicked ? boundedData(raw.data) : [],
    isRemote: raw.isRemote === true,
    // Dismissals never open the app; body clicks always do; actions follow their own flag.
    foreground: clicked && (actionForeground || (kind === EVENT_CLICKED && actionId === null)),
  };
}

/**
 * A worker-sent push message, or `null` when malformed.
 * @param {any} raw
 * @param {ServiceWorker | null} [worker]
 * @returns {PushMessageRecord | null}
 */
export function pushMessageOf(raw, worker) {
  if (raw === null || typeof raw !== 'object' || !isIdentifier(raw.id, NvNotificationsPolicy.maxNotificationIdBytes)) return null;
  const at = raw.receivedUnixMs;
  return {
    id: raw.id,
    title: singleLine(raw.title, NvNotificationsPolicy.maxNotificationTitleBytes),
    body: bodyText(raw.body, NvNotificationsPolicy.maxNotificationBodyBytes),
    url: linkOf(raw.url, worker),
    silent: raw.silent === true,
    data: boundedData(raw.data),
    receivedUnixMs: BigInt(Number.isSafeInteger(at) && at > 0 ? at : Date.now()),
  };
}

/**
 * A worker-sent subscription, `null` for "unsubscribed", `undefined` when malformed.
 * @param {any} raw
 * @returns {SubscriptionWire | null | undefined}
 */
export function subscriptionOf(raw) {
  if (raw === null) return null;
  if (typeof raw !== 'object') return undefined;
  const max = NvNotificationsPolicy.maxNotificationPushTokenBytes;
  if (!isValidUri(raw.endpoint, max) || !/^https:\/\//i.test(raw.endpoint)) return undefined;
  return {
    endpoint: raw.endpoint,
    p256dh: isIdentifier(raw.p256dh, max) ? raw.p256dh : null,
    auth: isIdentifier(raw.auth, max) ? raw.auth : null,
  };
}

/**
 * @typedef {{
 *   event(record: NotificationEventRecord): void,
 *   push(message: PushMessageRecord): void,
 *   subscription(sub: SubscriptionWire | null): void,
 *   controllerChanged(): void,
 * }} BridgeSink
 */

/** Listens for worker envelopes, de-duplicates them, and sends page -> worker messages. */
export class SwBridge {
  /**
   * @param {BridgeSink} sink
   * @param {ServiceWorkerContainer | undefined} container
   */
  constructor(sink, container) {
    this.sink = sink;
    this.container = container;
    /** Messages go to its current `active` worker (a worker update swaps it). */
    /** @type {ServiceWorkerRegistration | null} */
    this.registration = null;
    /** @type {Set<string>} */
    this.seen = new Set();
    this.messagesStarted = false;
    /** @param {MessageEvent} ev */
    this.onBroadcast = (ev) => this.receive(ev.data);
    /** @param {MessageEvent} ev */
    this.onMessage = (ev) => {
      // During an update the old controller and new active worker can both post clicks.
      const active = this.registration?.active;
      const sender = ev.source === active ? active : container?.controller;
      if (!sender || ev.source !== sender || ev.origin !== globalThis.location?.origin) return;
      if (ev.data?.type === NAVIGATE) {
        if (handledNavigations.has(ev)) return;
        handledNavigations.add(ev);
      }
      this.receive(ev.data, sender);
    };
    // A Service Worker update (or first `clients.claim()`) swaps the controller: re-attach.
    this.onControllerChange = () => sink.controllerChanged();
    this.channel = typeof BroadcastChannel === 'function' ? new BroadcastChannel(CHANNEL) : null;
    this.channel?.addEventListener('message', this.onBroadcast);
    if (container) {
      container.addEventListener('message', this.onMessage);
      container.addEventListener('controllerchange', this.onControllerChange);
      if (container.controller) this.startMessages();
    }
  }

  // A first visit has no controller. Keep cold-launch links queued until attach can verify them.
  startMessages() {
    if (this.messagesStarted || !this.container) return;
    this.messagesStarted = true;
    this.container.startMessages();
  }

  /**
   * Binds `registration`, then sends its worker `policy` and claims unacknowledged clicks.
   * @param {ServiceWorkerRegistration} registration
   * @param {ForegroundPresentation} policy
   */
  attach(registration, policy) {
    this.registration = registration;
    this.startMessages();
    this.sendPolicy(policy);
    this.post({ nv: CHANNEL, type: 'claim' });
  }

  /** @param {ForegroundPresentation} policy */
  sendPolicy(policy) {
    this.post({ nv: CHANNEL, type: 'policy', policy: { ...policy } });
  }

  /** @param {Record<string, unknown>} msg @param {ServiceWorker} [sender] */
  post(msg, sender) {
    try {
      // Before `ready` settles on a cold launch the controller still takes acks and claims.
      (sender ?? this.registration?.active ?? this.container?.controller)?.postMessage(msg);
    } catch {
      // A worker turning redundant mid-update rejects messages; the next message reaches its successor.
    }
  }

  /**
   * Handles one worker message (ignoring foreign traffic and duplicates).
   * @param {any} msg
   * @param {ServiceWorker} [sender] Only direct messages from our worker may navigate.
   */
  receive(msg, sender) {
    if (msg === null || typeof msg !== 'object' || msg.nv !== CHANNEL) return;
    if (msg.type === NAVIGATE && !sender) return;
    if (msg.type === 'handoff') {
      if (Array.isArray(msg.items)) {
        for (const item of msg.items) if (item?.type === 'event') this.receive(item, sender);
      }
      return;
    }
    if (typeof msg.boot !== 'string' || !Number.isSafeInteger(msg.seq)) return;
    const key = `${msg.boot}:${msg.seq}`;
    if (this.seen.has(key)) return;
    this.seen.add(key);
    if (this.seen.size > SEEN_CAPACITY) {
      const oldest = this.seen.values().next();
      if (!oldest.done) this.seen.delete(oldest.value);
    }
    const worker = sender ?? this.registration?.active ?? this.container?.controller;
    if (msg.type === NAVIGATE && sender) {
      navigate(msg, sender);
    } else if (msg.type === 'event') {
      const record = eventRecordOf(msg.record, worker);
      if (!record) return;
      // The worker holds clicks and replies (not dismissals) in its handoff until acknowledged.
      if (record.kind !== EVENT_DISMISSED) this.post({ nv: CHANNEL, type: 'ack', boot: msg.boot, seq: msg.seq }, sender);
      this.sink.event(record);
    } else if (msg.type === 'push') {
      const message = pushMessageOf(msg.message, worker);
      if (message) this.sink.push(message);
    } else if (msg.type === 'subscription') {
      const sub = subscriptionOf(msg.subscription);
      if (sub !== undefined) this.sink.subscription(sub);
    }
  }

  dispose() {
    this.channel?.removeEventListener('message', this.onBroadcast);
    this.channel?.close();
    this.channel = null;
    this.container?.removeEventListener('message', this.onMessage);
    this.container?.removeEventListener('controllerchange', this.onControllerChange);
    this.registration = null;
    this.seen.clear();
  }
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
