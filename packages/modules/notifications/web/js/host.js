// @ts-check
/**
 * Browser implementation of the `Notifications` hybrid module (`impl = "host"`), bound to Rust by
 * `nativeview_notifications::export_notifications_web_host!` and type-checked against the
 * generated `HybridNotificationsHost` (`web_host_js_typecheck`, [INV:web-host-generated-bindings]).
 *
 * Delivery prefers the page's active Service Worker registration (`showNotification`: action
 * buttons, images, notifications that outlive the tab, and the only path Android Chrome allows)
 * and falls back to `new Notification(...)` without one. Clicks, dismissals, inbound pushes, and
 * subscription rotations from the worker (`service-worker.js`) arrive through `SwBridge`; Web Push
 * subscriptions go through `push.js`, and session-scoped triggers through `Scheduler`.
 *
 * Validation and control-character sanitization run in Rust (`NotificationsRules`) before requests
 * reach this host; policy caps from `NvNotificationsPolicy` are also checked at this boundary.
 */

import { NvNotificationsPolicy } from './nv_notifications_policy.generated.js';
import {
  PushTransport,
  decodeVapidKey,
  ensureRegistration,
  pushRegistrationOf,
  subscribe,
  subscriptionWire,
} from './push.js';
import {
  PERM_DENIED,
  PERM_GRANTED,
  PERM_NOT_DETERMINED,
  badgeApi,
  closeQuietly,
  closeWorkerNotifications,
  getNotificationCtor,
  mapPermission,
  requestPermissionCompat,
  isPageVisible,
  serviceWorkerContainer,
  showOptions,
  workerAction,
} from './browser.js';
import { Scheduler, isDeferred } from './scheduler.js';
import { SwBridge } from './sw_bridge.js';
import { channelError, isIdentifier, pushConfigError, requestError } from './validate.js';

/** @typedef {import('../ts/notifications_hybrid.generated.js').HybridNotificationsHost} HybridNotificationsHost */
/** @typedef {import('../ts/notifications_hybrid.generated.js').ForegroundPresentation} ForegroundPresentation */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationEventRecord} NotificationEventRecord */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationEventKind} NotificationEventKind */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationPermission} NotificationPermission */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationRequest} NotificationRequest */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationChannelSpec} NotificationChannelSpec */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationsCapabilities} NotificationsCapabilities */
/** @typedef {import('../ts/notifications_hybrid.generated.js').PendingNotificationInfo} PendingNotificationInfo */
/** @typedef {import('../ts/notifications_hybrid.generated.js').PushRegisterConfig} PushRegisterConfig */
/** @typedef {import('../ts/notifications_hybrid.generated.js').PushRegistration} PushRegistration */
/** @typedef {import('../ts/notifications_hybrid.generated.js').PushMessageRecord} PushMessageRecord */
/** @typedef {import('../ts/notifications_hybrid.generated.js').HybridNotificationsEvents} HybridNotificationsEvents */
/** @typedef {import('@nativeview/host').HybridHostRuntime} HybridHostRuntime */

const EVENT_CLICKED = /** @type {NotificationEventKind} */ (1);
const EVENT_DISMISSED = /** @type {NotificationEventKind} */ (2);

/** @type {ForegroundPresentation} */
const PRESENT_ALL = Object.freeze({ showBanner: true, playSound: true, updateBadge: true, addToList: true });


/**
 * Chromium's `getNotifications()` permanently drops stored notifications that are not displayed
 * yet (the display is posted after `showNotification` stores them), so no read starts while a
 * show is in flight or within this window after one (`docs/UPSTREAM.md`).
 */
const SYNC_QUIET_MS = 2000;


/**
 * @param {PushRegistration | null} a
 * @param {PushRegistration} b
 */
function samePush(a, b) {
  return a !== null && a.token === b.token && a.webPushP256dh === b.webPushP256dh && a.webPushAuth === b.webPushAuth;
}

/** @implements {HybridNotificationsHost} */
class WebNotificationsHost {
  /**
   * @param {HybridNotificationsEvents | undefined} events
   * @param {HybridHostRuntime} rt
   */
  constructor(events, rt) {
    this.events = events;
    this.rt = rt;
    this.disposed = false;
    /** Delivered ids: the page `Notification`, or `null` when the Service Worker showed it. */
    /** @type {Map<string, Notification | null>} */
    this.delivered = new Map();
    /**
     * Worker shows not settled yet: id -> generation of its latest show (a replacement bumps it,
     * a cancel removes it, so a settling show knows whether it is still wanted).
     * @type {Map<string, number>}
     */
    this.showing = new Map();
    this.showGeneration = 0;
    /** No `getNotifications()` read before this time (see `SYNC_QUIET_MS`). */
    this.quietUntil = 0;
    /** Bumped by every local change to `delivered`, so an older `getNotifications()` result is dropped. */
    this.epoch = 0;
    /** @type {NotificationEventRecord[]} */
    this.queue = [];
    /** @type {PushMessageRecord[]} */
    this.pushQueue = [];
    /** @type {ForegroundPresentation} */
    this.presentation = PRESENT_ALL;
    /** @type {ServiceWorkerRegistration | null} */
    this.registration = null;
    /** @type {PushRegistration | null} */
    this.push = null;
    /** Bumped by every push state change, so a slower async result never overwrites a newer one. */
    this.pushEpoch = 0;
    this.scheduler = new Scheduler((request) => this.fireScheduled(request), NvNotificationsPolicy.maxNotificationPendingList);
    const container = serviceWorkerContainer();
    /** @type {SwBridge | null} */
    this.bridge = null;
    if (container) {
      this.bridge = new SwBridge(
        {
          event: (record) => this.onWorkerEvent(record),
          push: (message) => this.onPushMessage(message),
          subscription: (sub) => {
            this.pushEpoch += 1;
            this.setPush(sub && pushRegistrationOf(sub));
          },
          controllerChanged: () => this.onControllerChange(),
        },
        container,
      );
      container.getRegistration().then((reg) => reg && this.adopt(reg), () => {});
      container.ready.then((reg) => this.adopt(reg), () => {});
    }
  }

  /**
   * Starts delivering through `reg` once it has an active worker: sends the foreground policy,
   * claims cold-launch clicks, syncs delivered ids, and (unless `registerPush` is about to set it)
   * restores an existing push subscription.
   * @param {ServiceWorkerRegistration} reg
   * @param {{ restorePush?: boolean }} [options]
   */
  adopt(reg, { restorePush = true } = {}) {
    if (this.disposed || !reg.active || this.registration === reg) return;
    this.registration = reg;
    this.bridge?.attach(reg, this.presentation);
    this.syncDelivered();
    if (!restorePush) return;
    const epoch = this.pushEpoch;
    reg.pushManager?.getSubscription().then(
      (sub) => sub && !this.disposed && epoch === this.pushEpoch && this.setPush(pushRegistrationOf(subscriptionWire(sub))),
      () => {},
    );
  }

  /** A new controlling worker (update or first claim): re-send the policy and re-claim clicks. */
  onControllerChange() {
    const container = serviceWorkerContainer();
    container?.getRegistration().then(
      (reg) => {
        if (!reg?.active || this.disposed) return;
        if (reg === this.registration) this.bridge?.attach(reg, this.presentation);
        else this.adopt(reg);
      },
      () => {},
    );
  }

  /**
   * Runs `fn` with the worker registration, looking it up when `adopt` has not settled yet.
   * @param {(reg: ServiceWorkerRegistration) => void} fn
   */
  withRegistration(fn) {
    if (this.registration) fn(this.registration);
    else serviceWorkerContainer()?.getRegistration().then((reg) => reg && fn(reg), () => {});
  }

  /**
   * Refreshes the worker part of `delivered` from `getNotifications()`, unless a worker show may
   * still be settling (the cached ids are authoritative then).
   */
  syncDelivered() {
    if (this.showing.size > 0 || Date.now() < this.quietUntil) return;
    const epoch = this.epoch;
    this.registration?.getNotifications().then(
      (list) => {
        if (this.disposed || epoch !== this.epoch) return;
        // Foreign notifications (another script's, without `nvId` or tag) have no id to report.
        const live = new Set(list.map((n) => String(n.data?.nvId ?? n.tag)).filter((id) => id !== ''));
        for (const [id, notif] of this.delivered) {
          if (notif === null && !live.has(id)) this.delivered.delete(id);
        }
        for (const id of live) if (!this.delivered.has(id)) this.delivered.set(id, null);
      },
      () => {},
    );
  }

  /**
   * Queues `record` (evicting the oldest entry on overflow) and pushes it to the bound events sink.
   * @param {NotificationEventRecord} record
   */
  recordEvent(record) {
    if (this.queue.length >= NvNotificationsPolicy.maxNotificationPendingEvents) this.queue.shift();
    this.queue.push(record);
    if (!this.events) return;
    if (record.kind === EVENT_DISMISSED) this.events.dismissed(record.id);
    else this.events.clicked(record);
  }

  /** @param {NotificationEventRecord} record */
  onWorkerEvent(record) {
    this.epoch += 1;
    if (this.delivered.get(record.id) === null) this.delivered.delete(record.id);
    this.recordEvent(record);
  }

  /** @param {PushMessageRecord} message */
  onPushMessage(message) {
    // The worker relays a push before showing it.
    this.quietUntil = Date.now() + SYNC_QUIET_MS;
    if (this.pushQueue.length >= NvNotificationsPolicy.maxNotificationPendingEvents) this.pushQueue.shift();
    this.pushQueue.push(message);
    this.events?.pushReceived(message);
  }

  /**
   * Caches a (rotated) registration and emits `pushTokenChanged` when it differs; `null` clears.
   * @param {PushRegistration | null} registration
   */
  setPush(registration) {
    if (registration === null) {
      this.push = null;
      return;
    }
    if (samePush(this.push, registration)) return;
    this.push = registration;
    this.events?.pushTokenChanged(registration);
  }

  /** Action buttons the active worker can render (Chrome reports `Notification.maxActions`). */
  workerMaxActions() {
    if (!this.registration?.active) return 0;
    const browserMax = /** @type {{ maxActions?: number } | null} */ (getNotificationCtor())?.maxActions;
    return Math.min(NvNotificationsPolicy.maxNotificationActions, browserMax ?? NvNotificationsPolicy.maxNotificationActions);
  }

  /** @returns {NotificationsCapabilities} */
  capabilities() {
    const worker = Boolean(this.registration?.active);
    const canNotify = worker || getNotificationCtor() !== null;
    const remotePush = 'PushManager' in globalThis && serviceWorkerContainer() !== undefined;
    const maxActions = this.workerMaxActions();
    return {
      supportsScheduling: canNotify,
      supportsRepeatingSchedule: canNotify,
      supportsActionButtons: maxActions > 0,
      // Chromium renders text-input actions as reply fields on some platforms only (others show
      // a button) and a page cannot detect which, so replies are a bonus, never advertised.
      supportsInlineReply: false,
      supportsChannels: false,
      supportsAttachments: worker,
      supportsAppBadge: badgeApi() !== null,
      supportsRemotePush: remotePush,
      supportsSilentPush: false,
      supportsForegroundPolicy: canNotify,
      supportsSandboxedPortal: false,
      maxActions,
      maxAttachments: worker ? 1 : 0,
      pushTransport: remotePush ? PushTransport.WebPush : PushTransport.None,
      reserved0: 0,
      reserved1: 0,
    };
  }

  /** @returns {NotificationPermission} */
  checkPermission() {
    const Ctor = getNotificationCtor();
    if (!Ctor) return PERM_NOT_DETERMINED;
    return mapPermission(Ctor.permission);
  }

  /** @returns {Promise<NotificationPermission>} */
  async requestPermission() {
    const Ctor = getNotificationCtor();
    if (!Ctor || typeof Ctor.requestPermission !== 'function') {
      throw this.rt.fail(this.rt.Unsupported, 'Notification API is unavailable');
    }
    try {
      return mapPermission(await requestPermissionCompat(Ctor));
    } catch (err) {
      throw this.rt.fromDomError(err, this.rt.PermissionDenied);
    }
  }

  /**
   * Re-checks the shared policy caps at the JS boundary.
   * @param {NotificationRequest} request
   */
  validate(request) {
    const error = requestError(request);
    if (error) throw this.rt.fail(this.rt.InvalidArg, error);
  }

  /** @param {NotificationRequest} request */
  scheduleOrShow(request) {
    const Ctor = getNotificationCtor();
    if (!Ctor && !this.registration?.active) {
      throw this.rt.fail(this.rt.Unsupported, 'Notification API is unavailable');
    }
    this.validate(request);
    if (Ctor && mapPermission(Ctor.permission) === PERM_DENIED) {
      throw this.rt.fail(this.rt.PermissionDenied, 'Notification permission denied');
    }
    const { trigger } = request;
    if (isDeferred(trigger)) {
      this.scheduler.schedule({ ...request, trigger });
      return;
    }
    this.scheduler.cancel(request.id);
    this.deliver(request);
  }

  /**
   * Delivers a due scheduled request; failures (permission revoked meanwhile) drop it silently
   * because no caller is waiting.
   * @param {NotificationRequest} request
   */
  fireScheduled(request) {
    if (this.checkPermission() === PERM_DENIED) return;
    try {
      this.deliver(request);
    } catch {
      // Nothing to report to: the scheduling call already returned.
    }
  }

  /**
   * Shows `request` now, honoring the foreground policy while the page is visible.
   * @param {NotificationRequest} request
   */
  deliver(request) {
    const visible = isPageVisible();
    const policy = this.presentation;
    if (request.badge !== null && (!visible || policy.updateBadge)) this.applyBadge(request.badge);
    // The web has no "list only" delivery: a notification is shown or not at all.
    if (visible && !policy.showBanner && !policy.addToList) return;
    const silent = request.silent || (visible && !policy.playSound);

    this.epoch += 1;
    const previous = this.delivered.get(request.id);
    if (previous) closeQuietly(previous);
    this.delivered.delete(request.id);

    const reg = this.registration;
    if (reg?.active) {
      this.showViaWorker(reg, request, silent, this.beginShow(request.id));
      return;
    }
    const Ctor = getNotificationCtor();
    const container = serviceWorkerContainer();
    try {
      if (!Ctor) throw new TypeError('Notification API is unavailable');
      this.showInPage(Ctor, request, silent);
    } catch (err) {
      // Android Chrome forbids `new Notification()`; a controlled page reaches its worker instead.
      if (!container?.controller) {
        throw err instanceof TypeError
          ? this.rt.fail(this.rt.Unsupported, `Page notifications are unavailable here; register a Service Worker (${err.message})`)
          : this.rt.fromDomError(err, this.rt.IoError);
      }
      // Recorded now so a cancel or replacement before `ready` settles wins over this show.
      const generation = this.beginShow(request.id);
      container.ready.then(
        (r) => {
          if (this.disposed || this.showing.get(request.id) !== generation) return;
          this.adopt(r);
          this.showViaWorker(r, request, silent, generation);
        },
        () => this.endShow(request.id, generation, false),
      );
    }
  }

  /**
   * Records a worker show of `id` as delivered and in flight; returns its generation.
   * @param {string} id
   */
  beginShow(id) {
    this.epoch += 1;
    this.showGeneration += 1;
    this.delivered.set(id, null);
    this.showing.set(id, this.showGeneration);
    return this.showGeneration;
  }

  /**
   * Settles show `generation` of `id`. A show cancelled while in flight is closed again; a
   * superseded one is left to its replacement (same tag); a failed current one is forgotten.
   * @param {string} id
   * @param {number} generation
   * @param {boolean} shown
   */
  endShow(id, generation, shown) {
    this.quietUntil = Date.now() + SYNC_QUIET_MS;
    if (this.showing.get(id) === generation) {
      this.showing.delete(id);
      if (!shown && this.delivered.get(id) === null) this.delivered.delete(id);
    } else if (shown && !this.showing.has(id) && !this.delivered.has(id)) {
      this.withRegistration((reg) => closeWorkerNotifications(reg, id));
    }
  }

  /**
   * @param {ServiceWorkerRegistration} reg
   * @param {NotificationRequest} request
   * @param {boolean} silent
   * @param {number} generation from `beginShow`
   */
  showViaWorker(reg, request, silent, generation) {
    const { id } = request;
    const options = showOptions(request, silent);
    options.actions = request.actions.slice(0, this.workerMaxActions()).map(workerAction);
    reg.showNotification(request.title, options).then(
      () => this.endShow(id, generation, true),
      () => this.endShow(id, generation, false),
    );
  }

  /**
   * @param {typeof Notification} Ctor
   * @param {NotificationRequest} request
   * @param {boolean} silent
   */
  showInPage(Ctor, request, silent) {
    const notif = new Ctor(request.title, showOptions(request, silent));
    const { id } = request;
    this.delivered.set(id, notif);
    /** @param {NotificationEventKind} kind */
    const settle = (kind) => {
      if (this.delivered.get(id) === notif) this.delivered.delete(id);
      const clicked = kind === EVENT_CLICKED;
      this.recordEvent({
        kind,
        id,
        actionId: null,
        actionIndex: null,
        replyText: null,
        url: clicked ? request.url : null,
        data: clicked ? request.data : [],
        isRemote: false,
        foreground: clicked, // In-page notifications only report body clicks.
      });
    };
    notif.onclick = () => settle(EVENT_CLICKED);
    notif.onclose = () => settle(EVENT_DISMISSED);
    notif.onerror = () => {
      if (this.delivered.get(id) === notif) this.delivered.delete(id);
    };
  }

  /** @param {string} id */
  cancelNotification(id) {
    if (!isIdentifier(id, NvNotificationsPolicy.maxNotificationIdBytes)) throw this.rt.fail(this.rt.InvalidArg, 'Invalid notification id');
    this.scheduler.cancel(id);
    this.epoch += 1;
    this.showing.delete(id);
    const existing = this.delivered.get(id);
    this.delivered.delete(id);
    if (existing) closeQuietly(existing);
    else this.withRegistration((reg) => closeWorkerNotifications(reg, id));
  }

  cancelAll() {
    this.scheduler.clear();
    this.epoch += 1;
    this.showing.clear();
    for (const notif of this.delivered.values()) if (notif) closeQuietly(notif);
    this.delivered.clear();
    this.withRegistration((reg) => closeWorkerNotifications(reg));
  }

  /** @returns {PendingNotificationInfo[]} */
  listPending() {
    return this.scheduler.list();
  }

  /**
   * Delivered ids as last synced; each call also refreshes the worker part from the browser.
   * @returns {string[]}
   */
  listDelivered() {
    this.syncDelivered();
    return [...this.delivered.keys()];
  }

  /**
   * Malformed channels fail as invalid first, like every other host.
   * @param {NotificationChannelSpec} channel
   */
  upsertChannel(channel) {
    const error = channelError(channel);
    if (error) throw this.rt.fail(this.rt.InvalidArg, error);
    throw this.rt.fail(this.rt.Unsupported, 'Notification channels are unavailable on Web');
  }

  /** @param {string} channelId */
  deleteChannel(channelId) {
    if (!isIdentifier(channelId, NvNotificationsPolicy.maxNotificationChannelIdBytes)) throw this.rt.fail(this.rt.InvalidArg, 'Invalid channel id');
    throw this.rt.fail(this.rt.Unsupported, 'Notification channels are unavailable on Web');
  }

  /** @param {number} count */
  applyBadge(count) {
    const api = badgeApi();
    if (!api) return false;
    // Browsers reject badges outside an installed app; the request itself still succeeded.
    (count > 0 ? api.setAppBadge(count) : api.clearAppBadge()).catch(() => {});
    return true;
  }

  /** @param {number | null} count */
  setBadgeCount(count) {
    if (!this.applyBadge(count ?? 0)) {
      throw this.rt.fail(this.rt.Unsupported, 'Badging API (navigator.setAppBadge) is unavailable');
    }
  }

  /** @param {ForegroundPresentation} policy */
  setForegroundPresentation(policy) {
    this.presentation = Object.freeze({ ...policy });
    this.bridge?.sendPolicy(this.presentation);
  }

  /**
   * Subscribes to Web Push through the page's Service Worker (registering
   * `config.serviceWorkerPath` or the default drop-in worker when needed).
   * @param {PushRegisterConfig} config
   * @returns {Promise<PushRegistration>}
   */
  async registerPush(config) {
    const container = serviceWorkerContainer();
    if (!container || !('PushManager' in globalThis)) {
      throw this.rt.fail(this.rt.Unsupported, 'Web Push needs Service Worker and PushManager support in a secure context');
    }
    const configError = pushConfigError(config);
    if (configError) throw this.rt.fail(this.rt.InvalidArg, configError);
    const key = config.vapidPublicKey === null ? null : decodeVapidKey(config.vapidPublicKey);
    if (!key) {
      throw this.rt.fail(this.rt.InvalidArg, 'Web Push needs a base64url VAPID public key (65-byte uncompressed P-256 point)');
    }
    let permission = this.checkPermission();
    if (permission === PERM_NOT_DETERMINED) permission = await this.requestPermission();
    if (permission !== PERM_GRANTED) {
      throw this.rt.fail(this.rt.PermissionDenied, 'Notification permission is required for Web Push');
    }
    const epoch = (this.pushEpoch += 1);
    const disposed = () => this.rt.fail(this.rt.Cancelled, 'Notifications host disposed');
    const reg = await ensureRegistration(container, config.serviceWorkerPath).catch((err) => {
      throw this.pushError(err);
    });
    if (this.disposed) throw disposed();
    this.adopt(reg, { restorePush: false });
    const sub = await subscribe(reg, key).catch((err) => {
      throw this.pushError(err);
    });
    if (this.disposed) throw disposed();
    const registration = pushRegistrationOf(subscriptionWire(sub));
    // A newer register / unregister / rotation owns the cached state; this call still reports
    // the subscription it obtained.
    if (epoch === this.pushEpoch) this.setPush(registration);
    return registration;
  }

  /**
   * Maps a Service Worker / Push API failure; `AbortError` there is the push service failing,
   * not a user cancellation.
   * @param {unknown} err
   */
  pushError(err) {
    return err instanceof DOMException && err.name === 'AbortError'
      ? this.rt.fail(this.rt.IoError, `Push service error: ${err.message}`)
      : this.rt.fromDomError(err, this.rt.IoError);
  }

  /** @returns {Promise<void>} */
  async unregisterPush() {
    const container = serviceWorkerContainer();
    const epoch = (this.pushEpoch += 1);
    try {
      const reg = this.registration ?? (await container?.getRegistration());
      const sub = await reg?.pushManager?.getSubscription();
      if (sub) await sub.unsubscribe();
    } catch (err) {
      throw this.rt.fromDomError(err, this.rt.IoError);
    }
    if (epoch === this.pushEpoch) this.push = null;
  }

  /** @returns {PushRegistration | null} */
  currentPushRegistration() {
    return this.push;
  }

  /** @returns {PushMessageRecord[]} */
  pollPushMessages() {
    const out = this.pushQueue;
    this.pushQueue = [];
    return out;
  }

  /**
   * Stops timers and in-page notifications (their handlers die with this host). Worker
   * notifications stay in the tray: they outlive the page by design.
   */
  dispose() {
    this.disposed = true;
    this.pushEpoch += 1;
    this.showing.clear();
    this.scheduler.clear();
    for (const notif of this.delivered.values()) if (notif) closeQuietly(notif);
    this.delivered.clear();
    this.bridge?.dispose();
    this.bridge = null;
    this.registration = null;
    this.queue = [];
    this.pushQueue = [];
    this.events = undefined;
  }

  /** @returns {NotificationEventRecord[]} */
  pollEvents() {
    const out = this.queue;
    this.queue = [];
    return out;
  }
}

/** @type {import('../ts/notifications_hybrid.generated.js').CreateNotificationsHost} */
export const createNotificationsHost = (events, rt) => new WebNotificationsHost(events, rt);
