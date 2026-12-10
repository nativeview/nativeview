// @ts-check
/**
 * Page side of the Service Worker protocol shared with `service-worker.js` (which is a
 * self-contained classic script and repeats `CHANNEL` and the message `type` strings).
 *
 * Worker -> page envelopes `{ nv: CHANNEL, boot, seq, type, ... }` arrive on both
 * `BroadcastChannel(CHANNEL)` and `navigator.serviceWorker` `message`; `(boot, seq)` names each
 * envelope uniquely per worker lifetime, so a bounded seen-set drops the second copy and any
 * replay from the cold-launch handoff:
 * - `event`: `{ record }` (notification click / action / dismiss), a click acknowledged with `ack`;
 * - `push`: `{ message }` (inbound push payload);
 * - `subscription`: `{ subscription }` (rotated push subscription or `null`);
 * - `handoff`: `{ items }` (unacknowledged clicks, the reply to `claim`).
 *
 * Page -> worker: `claim` (on attach), `ack` `{ boot, seq }`, and `policy` `{ policy }`.
 * Everything a worker sends is untrusted input: it is re-bounded here with the shared policy caps.
 */

import { NvNotificationsPolicy } from './nv_notifications_policy.generated.js';

/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationDataEntry} NotificationDataEntry */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationEventRecord} NotificationEventRecord */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationEventKind} NotificationEventKind */
/** @typedef {import('../ts/notifications_hybrid.generated.js').PushMessageRecord} PushMessageRecord */
/** @typedef {import('../ts/notifications_hybrid.generated.js').ForegroundPresentation} ForegroundPresentation */
/** @typedef {{ endpoint: string, p256dh: string | null, auth: string | null }} SubscriptionWire */

export const CHANNEL = 'nv.notifications.v2';

const EVENT_CLICKED = /** @type {NotificationEventKind} */ (1);
const EVENT_DISMISSED = /** @type {NotificationEventKind} */ (2);

const P = NvNotificationsPolicy;
const SEEN_CAPACITY = 4 * P.maxNotificationPendingEvents;
const CONTROL_CHARS = /[\u0000-\u0008\u000B-\u001F\u007F]/g;
const ENCODER = new TextEncoder();
const DECODER = new TextDecoder();

/**
 * `value` as a string of at most `maxBytes` UTF-8 bytes with C0 controls (but `\t` / `\n`)
 * removed; `null` when it is not a non-empty string.
 * @param {unknown} value
 * @param {number} maxBytes
 * @returns {string | null}
 */
export function boundedText(value, maxBytes) {
  if (typeof value !== 'string') return null;
  const clean = value.replace(CONTROL_CHARS, '');
  if (clean.length === 0) return null;
  const bytes = ENCODER.encode(clean);
  if (bytes.length <= maxBytes) return clean;
  return DECODER.decode(bytes.subarray(0, maxBytes)).replace(/\uFFFD+$/, '') || null;
}

/**
 * Key-value metadata from an array of `{ key, value }` or a plain object, bounded by the policy.
 * @param {unknown} raw
 * @returns {NotificationDataEntry[]}
 */
export function boundedData(raw) {
  /** @type {[unknown, unknown][]} */
  let pairs = [];
  if (Array.isArray(raw)) {
    pairs = raw.map((e) => (e !== null && typeof e === 'object' ? [e.key, e.value] : [null, null]));
  } else if (raw !== null && typeof raw === 'object') {
    pairs = Object.entries(raw);
  }
  /** @type {NotificationDataEntry[]} */
  const out = [];
  for (const [k, v] of pairs) {
    if (out.length >= P.maxNotificationDataEntries) break;
    const key = boundedText(k, P.maxNotificationDataKeyBytes);
    if (key === null) continue;
    const value = typeof v === 'string' ? v : v === null || v === undefined ? '' : JSON.stringify(v);
    out.push({ key, value: boundedText(value, P.maxNotificationDataValueBytes) ?? '' });
  }
  return out;
}

/**
 * A worker-sent event record, or `null` when malformed.
 * @param {any} raw
 * @returns {NotificationEventRecord | null}
 */
export function eventRecordOf(raw) {
  if (raw === null || typeof raw !== 'object') return null;
  const id = boundedText(raw.id, P.maxNotificationIdBytes);
  if (id === null || (raw.kind !== EVENT_CLICKED && raw.kind !== EVENT_DISMISSED)) return null;
  const clicked = raw.kind === EVENT_CLICKED;
  const actionId = clicked ? boundedText(raw.actionId, P.maxNotificationActionIdBytes) : null;
  const index = raw.actionIndex;
  return {
    kind: raw.kind,
    id,
    actionId,
    actionIndex: actionId !== null && Number.isInteger(index) && index >= 0 && index < P.maxNotificationActions ? index : null,
    replyText: null,
    url: clicked ? boundedText(raw.url, P.maxNotificationUrlBytes) : null,
    data: clicked ? boundedData(raw.data) : [],
    isRemote: raw.isRemote === true,
  };
}

/**
 * A worker-sent push message, or `null` when malformed.
 * @param {any} raw
 * @returns {PushMessageRecord | null}
 */
export function pushMessageOf(raw) {
  if (raw === null || typeof raw !== 'object') return null;
  const id = boundedText(raw.id, P.maxNotificationIdBytes);
  if (id === null) return null;
  const at = raw.receivedUnixMs;
  return {
    id,
    title: boundedText(raw.title, P.maxNotificationTitleBytes),
    body: boundedText(raw.body, P.maxNotificationBodyBytes),
    url: boundedText(raw.url, P.maxNotificationUrlBytes),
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
  const endpoint = boundedText(raw.endpoint, P.maxNotificationPushTokenBytes);
  if (endpoint === null) return undefined;
  return {
    endpoint,
    p256dh: boundedText(raw.p256dh, P.maxNotificationPushTokenBytes),
    auth: boundedText(raw.auth, P.maxNotificationPushTokenBytes),
  };
}

/**
 * @typedef {{
 *   event(record: NotificationEventRecord): void,
 *   push(message: PushMessageRecord): void,
 *   subscription(sub: SubscriptionWire | null): void,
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
    /** @param {MessageEvent} ev */
    this.onMessage = (ev) => this.receive(ev.data);
    this.channel = typeof BroadcastChannel === 'function' ? new BroadcastChannel(CHANNEL) : null;
    this.channel?.addEventListener('message', this.onMessage);
    if (container) {
      container.addEventListener('message', this.onMessage);
      // Delivers messages queued before this listener existed (cold-launch clicks).
      container.startMessages();
    }
  }

  /**
   * Binds `registration`, then sends its worker `policy` and claims unacknowledged clicks.
   * @param {ServiceWorkerRegistration} registration
   * @param {ForegroundPresentation} policy
   */
  attach(registration, policy) {
    this.registration = registration;
    this.sendPolicy(policy);
    this.post({ nv: CHANNEL, type: 'claim' });
  }

  /** @param {ForegroundPresentation} policy */
  sendPolicy(policy) {
    this.post({ nv: CHANNEL, type: 'policy', policy: { ...policy } });
  }

  /** @param {Record<string, unknown>} msg */
  post(msg) {
    try {
      this.registration?.active?.postMessage(msg);
    } catch {
      // A worker turning redundant mid-update rejects messages; the next message reaches its successor.
    }
  }

  /**
   * Handles one worker message (ignoring foreign traffic and duplicates).
   * @param {any} msg
   */
  receive(msg) {
    if (msg === null || typeof msg !== 'object' || msg.nv !== CHANNEL) return;
    if (msg.type === 'handoff') {
      if (Array.isArray(msg.items)) for (const item of msg.items) this.receive(item);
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
    if (msg.type === 'event') {
      const record = eventRecordOf(msg.record);
      if (!record) return;
      if (record.kind === EVENT_CLICKED) this.post({ nv: CHANNEL, type: 'ack', boot: msg.boot, seq: msg.seq });
      this.sink.event(record);
    } else if (msg.type === 'push') {
      const message = pushMessageOf(msg.message);
      if (message) this.sink.push(message);
    } else if (msg.type === 'subscription') {
      const sub = subscriptionOf(msg.subscription);
      if (sub !== undefined) this.sink.subscription(sub);
    }
  }

  dispose() {
    this.channel?.removeEventListener('message', this.onMessage);
    this.channel?.close();
    this.channel = null;
    this.container?.removeEventListener('message', this.onMessage);
    this.registration = null;
    this.seen.clear();
  }
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
