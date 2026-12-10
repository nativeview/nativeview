// @ts-check
/**
 * Session-scoped local scheduling for the browser notifications host: `NotificationTrigger`
 * (`DelaySeconds`, `UnixTimestampMs`, `CalendarDaily`, `CalendarWeekly`, repeating) mapped onto
 * page timers. The web platform has no persistent notification trigger API, so schedules live only
 * while the page is open; `list()` reports exactly what is armed.
 *
 * `setTimeout` caps its delay at `MAX_TIMEOUT_MS` (~24.8 days, larger values fire at once), so a
 * longer wait re-arms in capped steps until its fire time.
 */

/** @typedef {import('../ts/notifications_hybrid.generated.js')} Gen */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationRequest} NotificationRequest */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationTrigger} NotificationTrigger */
/** @typedef {import('../ts/notifications_hybrid.generated.js').PendingNotificationInfo} PendingNotificationInfo */

/** @type {Gen['NotificationTriggerKind']} */
export const TriggerKind = { Immediate: 0, DelaySeconds: 1, UnixTimestampMs: 2, CalendarDaily: 3, CalendarWeekly: 4 };

/** Largest delay `setTimeout` honors (`2^31 - 1` ms). */
export const MAX_TIMEOUT_MS = 0x7fffffff;
/** Largest representable `Date` time value (ms); fire times clamp here. */
const MAX_DATE_MS = 8.64e15;
const DAY_MS = 86_400_000;

/**
 * Whether `trigger` defers delivery (anything but absent / `Immediate`).
 * @param {NotificationTrigger | null} trigger
 * @returns {trigger is NotificationTrigger}
 */
export function isDeferred(trigger) {
  return trigger !== null && trigger.kind !== TriggerKind.Immediate;
}

/**
 * Whether a deferred `trigger` is one this scheduler can arm (the shape `NotificationsRules`
 * admits; re-checked so a malformed interval can never spin a zero-delay timer loop).
 * @param {NotificationTrigger} t
 * @returns {boolean}
 */
export function isValidTrigger(t) {
  const v = t.valueI64;
  const clock = t.hour <= 23 && t.minute <= 59;
  switch (t.kind) {
    case TriggerKind.DelaySeconds:
      return v > 0n && (!t.repeats || v >= 60n);
    case TriggerKind.UnixTimestampMs:
      return v > 0n && !t.repeats;
    case TriggerKind.CalendarDaily:
      return clock;
    case TriggerKind.CalendarWeekly:
      return clock && t.weekday >= 1 && t.weekday <= 7;
    default:
      return false;
  }
}

/**
 * The next local `(hour, minute)` (on ISO `weekday` when non-zero) strictly after `after`.
 * @param {number} after epoch ms
 * @param {number} hour
 * @param {number} minute
 * @param {number} weekday ISO `1` = Monday .. `7` = Sunday, `0` = any day
 * @returns {number}
 */
export function nextCalendarMs(after, hour, minute, weekday) {
  const d = new Date(after);
  d.setHours(hour, minute, 0, 0);
  for (let i = 0; i < 8; i += 1) {
    const iso = d.getDay() === 0 ? 7 : d.getDay();
    if (d.getTime() > after && (weekday === 0 || iso === weekday)) return d.getTime();
    // `setDate` keeps local wall time across DST changes (adding 24h would drift by an hour).
    d.setDate(d.getDate() + 1);
    d.setHours(hour, minute, 0, 0);
  }
  return after + 7 * DAY_MS;
}

/**
 * The first fire time (epoch ms) of a deferred `trigger` scheduled at `now`.
 * @param {NotificationTrigger} trigger
 * @param {number} now
 * @returns {number}
 */
export function firstFireMs(trigger, now) {
  switch (trigger.kind) {
    case TriggerKind.DelaySeconds:
      return Math.min(now + Number(trigger.valueI64) * 1000, MAX_DATE_MS);
    case TriggerKind.UnixTimestampMs:
      return Math.min(Math.max(Number(trigger.valueI64), now), MAX_DATE_MS);
    case TriggerKind.CalendarDaily:
      return nextCalendarMs(now, trigger.hour, trigger.minute, 0);
    case TriggerKind.CalendarWeekly:
      return nextCalendarMs(now, trigger.hour, trigger.minute, trigger.weekday);
    default:
      return now;
  }
}

/**
 * The fire time after a repeating `trigger` fired at `firedAt`, skipping occurrences a throttled
 * or suspended page already missed by `now` (no burst of stale notifications on wake).
 * @param {NotificationTrigger} trigger
 * @param {number} firedAt
 * @param {number} now
 * @returns {number}
 */
export function repeatFireMs(trigger, firedAt, now) {
  if (trigger.kind === TriggerKind.DelaySeconds) {
    const interval = Number(trigger.valueI64) * 1000;
    const missed = Math.max(0, Math.floor((now - firedAt) / interval));
    return Math.min(firedAt + (missed + 1) * interval, MAX_DATE_MS);
  }
  const weekday = trigger.kind === TriggerKind.CalendarWeekly ? trigger.weekday : 0;
  return nextCalendarMs(Math.max(firedAt, now), trigger.hour, trigger.minute, weekday);
}

/**
 * @typedef {{
 *   request: NotificationRequest & { trigger: NotificationTrigger },
 *   fireAt: number,
 *   timer: ReturnType<typeof setTimeout> | null,
 * }} Entry
 */

/** Armed schedules keyed by notification id, oldest first. */
export class Scheduler {
  /**
   * @param {(request: NotificationRequest) => void} fire delivers a due request
   * @param {number} capacity most tracked schedules; the oldest is dropped on overflow
   */
  constructor(fire, capacity) {
    this.fire = fire;
    this.capacity = capacity;
    /** @type {Map<string, Entry>} */
    this.entries = new Map();
  }

  /**
   * Arms `request` (replacing a schedule with the same id); `false` for an invalid trigger.
   * @param {NotificationRequest & { trigger: NotificationTrigger }} request
   * @returns {boolean}
   */
  schedule(request) {
    if (!isValidTrigger(request.trigger)) return false;
    this.cancel(request.id);
    if (this.entries.size >= this.capacity) {
      const oldest = this.entries.keys().next();
      if (!oldest.done) this.cancel(oldest.value);
    }
    /** @type {Entry} */
    const entry = { request, fireAt: firstFireMs(request.trigger, Date.now()), timer: null };
    this.entries.set(request.id, entry);
    this.arm(entry);
    return true;
  }

  /** @param {Entry} entry */
  arm(entry) {
    const delay = Math.min(Math.max(entry.fireAt - Date.now(), 0), MAX_TIMEOUT_MS);
    entry.timer = setTimeout(() => this.wake(entry), delay);
  }

  /** @param {Entry} entry */
  wake(entry) {
    entry.timer = null;
    if (this.entries.get(entry.request.id) !== entry) return;
    const now = Date.now();
    if (now < entry.fireAt) {
      this.arm(entry);
      return;
    }
    const { trigger } = entry.request;
    if (trigger.repeats) {
      entry.fireAt = repeatFireMs(trigger, entry.fireAt, now);
      this.arm(entry);
    } else {
      this.entries.delete(entry.request.id);
    }
    this.fire(entry.request);
  }

  /**
   * Disarms the schedule for `id`; `true` when one existed.
   * @param {string} id
   * @returns {boolean}
   */
  cancel(id) {
    const entry = this.entries.get(id);
    if (!entry) return false;
    if (entry.timer !== null) clearTimeout(entry.timer);
    this.entries.delete(id);
    return true;
  }

  clear() {
    for (const id of [...this.entries.keys()]) this.cancel(id);
  }

  /** @returns {PendingNotificationInfo[]} */
  list() {
    return [...this.entries.values()].map(({ request, fireAt }) => ({
      id: request.id,
      title: request.title,
      channelId: request.channelId,
      nextFireUnixMs: BigInt(Math.round(fireAt)),
      repeats: request.trigger.repeats,
    }));
  }
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
