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
/**
 * A deep link from the worker if it passes the shared URI policy, else `null`.
 * @param {unknown} url
 */
const linkOf = (url) => (isValidUri(url, NvNotificationsPolicy.maxNotificationUrlBytes) ? url : null);

/**
 * A worker-sent event record, or `null` when malformed (invalid ids drop the record).
 * @param {any} raw
 * @returns {NotificationEventRecord | null}
 */
export function eventRecordOf(raw) {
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
    url: clicked ? linkOf(raw.url) : null,
    data: clicked ? boundedData(raw.data) : [],
    isRemote: raw.isRemote === true,
    // Dismissals never open the app; body clicks always do; actions follow their own flag.
    foreground: clicked && (actionForeground || (kind === EVENT_CLICKED && actionId === null)),
  };
}

/**
 * A worker-sent push message, or `null` when malformed.
 * @param {any} raw
 * @returns {PushMessageRecord | null}
 */
export function pushMessageOf(raw) {
  if (raw === null || typeof raw !== 'object' || !isIdentifier(raw.id, NvNotificationsPolicy.maxNotificationIdBytes)) return null;
  const at = raw.receivedUnixMs;
  return {
    id: raw.id,
    title: singleLine(raw.title, NvNotificationsPolicy.maxNotificationTitleBytes),
    body: bodyText(raw.body, NvNotificationsPolicy.maxNotificationBodyBytes),
    url: linkOf(raw.url),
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
    /** @param {MessageEvent} ev */
    this.onMessage = (ev) => this.receive(ev.data);
    // A Service Worker update (or first `clients.claim()`) swaps the controller: re-attach.
    this.onControllerChange = () => sink.controllerChanged();
    this.channel = typeof BroadcastChannel === 'function' ? new BroadcastChannel(CHANNEL) : null;
    this.channel?.addEventListener('message', this.onMessage);
    if (container) {
      container.addEventListener('message', this.onMessage);
      container.addEventListener('controllerchange', this.onControllerChange);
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
      // Before `ready` settles on a cold launch the controller still takes acks and claims.
      (this.registration?.active ?? this.container?.controller)?.postMessage(msg);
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
      // The worker holds clicks and replies (not dismissals) in its handoff until acknowledged.
      if (record.kind !== EVENT_DISMISSED) this.post({ nv: CHANNEL, type: 'ack', boot: msg.boot, seq: msg.seq });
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
    this.container?.removeEventListener('controllerchange', this.onControllerChange);
    this.registration = null;
    this.seen.clear();
  }
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
