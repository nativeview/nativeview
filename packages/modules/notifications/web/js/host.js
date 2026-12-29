// @ts-check
/**
 * Browser implementation of the `Notifications` hybrid module (`impl = "host"`), bound by
 * `export_notifications_web_host!` and type-checked against `NotificationsProvider`.
 * Prefers the active Service Worker (`showNotification`), falling back to `new Notification(...)`.
 */

import { NvNotificationsPolicy } from './nv_notifications_policy.generated.js';
import {
  PushTransport, decodeVapidKey, ensureRegistration, pendingWorkerFor,
  pushRegistrationOf, registerWorkerOnce, subscribe, subscriptionWire, whenActive,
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

/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationsProvider} NotificationsProvider */
/** @typedef {import('../ts/notifications_hybrid.generated.js').ForegroundPresentation} ForegroundPresentation */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationEventRecord} NotificationEventRecord */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationEventKind} NotificationEventKind */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationPermission} NotificationPermission */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationRequest} NotificationRequest */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationChannelSpec} NotificationChannelSpec */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationsCapabilities} NotificationsCapabilities */
/** @typedef {import('../ts/notifications_hybrid.generated.js').LiveSurfaceKind} LiveSurfaceKind */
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


const SYNC_QUIET_MS = 2000;

/** @type {Set<WebNotificationsHost>} */
const activeHosts = new Set();

/** @param {PushRegistration | null} a @param {PushRegistration} b */
function samePush(a, b) {
  return a !== null && a.token === b.token && a.webPushP256dh === b.webPushP256dh && a.webPushAuth === b.webPushAuth;
}

/** @implements {NotificationsProvider} */
class WebNotificationsHost {
  /** @param {HybridNotificationsEvents | undefined} events @param {HybridHostRuntime} rt */
  constructor(events, rt) {
    this.events = events;
    this.rt = rt;
    this.disposed = false;
    /** @type {Map<string, Notification | null>} */
    this.delivered = new Map();
    /** @type {Map<string, bigint>} */
    this.liveRevs = new Map();
    /** @type {Map<string, number>} */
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
    /** @type {Promise<ServiceWorkerRegistration | null> | null} */
    this.pendingRegistration = null;
    /** @type {PushRegistration | null} */
    this.push = null;
    /** Bumped by every push state change, so a slower async result never overwrites a newer one. */
    this.pushEpoch = 0;
    this.scheduler = new Scheduler((request) => this.fireScheduled(request), NvNotificationsPolicy.maxNotificationPendingList);
    activeHosts.add(this);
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
      container.getRegistration().then((reg) => {
        if (!reg || this.disposed) return;
        if (reg.active) return this.adopt(reg);
        const pending = whenActive(reg).then(
          (active) => {
            if (this.pendingRegistration === pending) this.pendingRegistration = null;
            this.adopt(active);
            return active;
          },
          () => {
            if (this.pendingRegistration === pending) this.pendingRegistration = null;
            return null;
          },
        );
        this.pendingRegistration = pending;
      }, () => {});
      container.ready.then((reg) => this.adopt(reg), () => {});
    }
  }

  /** @param {ServiceWorkerRegistration} reg @param {{ restorePush?: boolean }} [options] */
  adopt(reg, { restorePush = true } = {}) {
    if (this.disposed || !reg.active || this.registration === reg) return;
    this.pendingRegistration = null;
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

  /** @param {(reg: ServiceWorkerRegistration) => void} fn */
  withRegistration(fn) {
    if (this.registration) fn(this.registration);
    else serviceWorkerContainer()?.getRegistration().then((reg) => reg && fn(reg), () => {});
  }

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

  /** @param {NotificationEventRecord} record */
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
    this.liveRevs.delete(record.id);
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

  /** @param {PushRegistration | null} registration */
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
      liveSurface: /** @type {LiveSurfaceKind} */ (canNotify ? 6 : 0),
      supportsLivePromoted: false,
      supportsLiveProgress: canNotify,
      supportsLiveTimer: false,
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

  /** @param {NotificationRequest} request */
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

  /** @param {NotificationRequest} request */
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
    let isLiveUpdate = false;
    if (request.live) {
      const prevRev = this.liveRevs.get(request.id);
      if (prevRev !== undefined) {
        if (request.live.rev < prevRev) return;
        isLiveUpdate = true;
      }
      if (this.liveRevs.size >= 64 && !this.liveRevs.has(request.id)) {
        const oldestKey = this.liveRevs.keys().next().value;
        if (oldestKey !== undefined) this.liveRevs.delete(oldestKey);
      }
      const liveRev = request.live.rev;
      this.liveRevs.set(request.id, liveRev);
      if (request.live.phase === 1 && request.live.dismissAfterEpochS != null) {
        const delayMs = Number(request.live.dismissAfterEpochS) * 1000 - Date.now();
        if (delayMs <= 0) {
          this.cancelNotification(request.id);
          return;
        }
        setTimeout(() => {
          if (this.liveRevs.get(request.id) === liveRev) {
            this.cancelNotification(request.id);
          }
        }, Math.min(delayMs, 2147483647));
      }
    }
    const visible = isPageVisible();
    const policy = this.presentation;
    if (request.badge !== null && (!visible || policy.updateBadge)) this.applyBadge(request.badge);
    if (visible && !policy.showBanner && !policy.addToList) return;
    const silent = request.silent || isLiveUpdate || (visible && !policy.playSound);

    this.epoch += 1;
    const previous = this.delivered.get(request.id);
    if (previous) closeQuietly(previous);
    this.delivered.delete(request.id);

    const reg = this.registration;
    if (reg?.active) {
      this.showViaWorker(reg, request, silent, this.beginShow(request.id), isLiveUpdate);
      return;
    }
    const Ctor = getNotificationCtor();
    const container = serviceWorkerContainer();
    try {
      if (!Ctor) throw new TypeError('Notification API is unavailable');
      this.showInPage(Ctor, request, silent, isLiveUpdate);
    } catch (err) {
      /** @type {Promise<ServiceWorkerRegistration | null> | null} */
      const workerWait =
        (container?.controller ? container.ready : null) ??
        pendingWorkerFor(container) ??
        this.pendingRegistration;
      if (!workerWait) {
        throw err instanceof TypeError
          ? this.rt.fail(this.rt.Unsupported, `Page notifications are unavailable here; register a Service Worker (${err.message})`)
          : this.rt.fromDomError(err, this.rt.IoError);
      }
      const generation = this.beginShow(request.id);
      workerWait.then((r) => {
        if (this.disposed || this.showing.get(request.id) !== generation) return;
        const target = this.registration?.active ? this.registration : r;
        if (!target?.active) return this.endShow(request.id, generation, false);
        if (target !== this.registration) this.adopt(target);
        this.showViaWorker(target, request, silent, generation, isLiveUpdate);
      }, () => this.endShow(request.id, generation, false));
    }
  }

  /** @param {string} id */
  beginShow(id) {
    this.epoch += 1;
    this.showGeneration += 1;
    this.delivered.set(id, null);
    this.showing.set(id, this.showGeneration);
    return this.showGeneration;
  }

  /** @param {string} id @param {number} generation @param {boolean} shown */
  endShow(id, generation, shown) {
    this.quietUntil = Date.now() + SYNC_QUIET_MS;
    if (this.showing.get(id) === generation) {
      this.showing.delete(id);
      if (!shown && this.delivered.get(id) === null) this.delivered.delete(id);
    } else if (shown && !this.showing.has(id) && !this.delivered.has(id)) {
      this.withRegistration((reg) => closeWorkerNotifications(reg, id));
    }
  }

  /** @param {ServiceWorkerRegistration} reg @param {NotificationRequest} request @param {boolean} silent @param {number} generation @param {boolean} [isLiveUpdate] */
  showViaWorker(reg, request, silent, generation, isLiveUpdate = false) {
    const { id } = request;
    const options = showOptions(request, silent, isLiveUpdate);
    options.actions = request.actions.slice(0, this.workerMaxActions()).map(workerAction);
    reg.showNotification(request.title, options).then(
      () => this.endShow(id, generation, true),
      () => this.endShow(id, generation, false),
    );
  }

  /** @param {typeof Notification} Ctor @param {NotificationRequest} request @param {boolean} silent @param {boolean} [isLiveUpdate] */
  showInPage(Ctor, request, silent, isLiveUpdate = false) {
    const notif = new Ctor(request.title, showOptions(request, silent, isLiveUpdate));
    const { id } = request;
    this.delivered.set(id, notif);
    /** @param {NotificationEventKind} kind */
    const settle = (kind) => {
      if (this.delivered.get(id) === notif) {
        this.delivered.delete(id);
        this.liveRevs.delete(id);
      }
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
    this.liveRevs.delete(id);
    const existing = this.delivered.get(id);
    this.delivered.delete(id);
    if (existing) closeQuietly(existing);
    else this.withRegistration((reg) => closeWorkerNotifications(reg, id));
  }

  cancelAll() {
    this.scheduler.clear();
    this.epoch += 1;
    this.showing.clear();
    this.liveRevs.clear();
    for (const notif of this.delivered.values()) if (notif) closeQuietly(notif);
    this.delivered.clear();
    this.withRegistration((reg) => closeWorkerNotifications(reg));
  }

  cancelAllPackage() {
    this.cancelAll();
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
    this.pendingRegistration = null;
    activeHosts.delete(this);
    this.pushEpoch += 1;
    this.showing.clear();
    this.liveRevs.clear();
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

/** @param {string} [path] @param {string} [scope] @returns {Promise<ServiceWorkerRegistration | null>} */
export const registerNotificationsServiceWorker = (path, scope) =>
  registerWorkerOnce(serviceWorkerContainer(), path, scope, (reg) => {
    for (const host of activeHosts) host.adopt(reg);
  });

/** @type {import('../ts/notifications_hybrid.generated.js').CreateNotificationsHost} */
export const createNotificationsHost = (events, rt) => new WebNotificationsHost(events, rt);
