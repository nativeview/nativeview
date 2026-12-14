// @ts-check
/**
 * The notification contract at the JS boundary, mirroring `nativeview_notifications::validate`
 * (`src/validate.rs`) rule for rule: identifiers, single-line / body text, the shared URI policy
 * (deep links, attachments, Service Worker paths), attachments, actions, data entries, triggers,
 * channels, and push registration config. Rust validates before a request reaches the host;
 * this module re-checks direct calls and sanitizes what the Service Worker relays (untrusted
 * push payloads).
 *
 * Character classes follow Rust: `char::is_control` (Cc), `char::is_whitespace` (`White_Space`),
 * Bidi marks / overrides / isolates and line / paragraph separators, and zero-width formatting
 * characters (rejected in identifiers and URIs, never counted as visible content, but kept in
 * text, where the joiner forms emoji sequences).
 */

import { NvNotificationsPolicy } from './nv_notifications_policy.generated.js';

/** @typedef {import('../ts/notifications_hybrid.generated.js')} Gen */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationChannelSpec} NotificationChannelSpec */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationAttachment} NotificationAttachment */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationAction} NotificationAction */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationDataEntry} NotificationDataEntry */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationRequest} NotificationRequest */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationTrigger} NotificationTrigger */
/** @typedef {import('../ts/notifications_hybrid.generated.js').LiveNotification} LiveNotification */
/** @typedef {import('../ts/notifications_hybrid.generated.js').PushRegisterConfig} PushRegisterConfig */

/** @type {Gen['NotificationTriggerKind']} */
export const TriggerKind = { Immediate: 0, DelaySeconds: 1, UnixTimestampMs: 2, CalendarDaily: 3, CalendarWeekly: 4 };

const ACTION_BUTTON = 0;

/** `char::is_control`: C0, DEL, and C1. */
const CC = '\\u0000-\\u001F\\u007F-\\u009F';
/** `char::is_whitespace` (Unicode `White_Space`). */
const WS = '\\t\\n\\u000B\\f\\r \\u0085\\u00A0\\u1680\\u2000-\\u200A\\u2028\\u2029\\u202F\\u205F\\u3000';
/** Bidi marks / overrides / isolates and line / paragraph separators. */
const BIDI = '\\u061C\\u200E\\u200F\\u2028-\\u202E\\u2066-\\u2069';
/** Zero-width and invisible formatting characters. */
const ZW = '\\u00AD\\u034F\\u180E\\u200B-\\u200D\\u2060\\uFEFF';

const VISIBLE = new RegExp(`[^${CC}${WS}${BIDI}${ZW}]`);
const IDENTIFIER_BAD = new RegExp(`[${CC}${WS}${BIDI}${ZW}]`);
const URI_BAD = new RegExp(`[${CC}${BIDI}${ZW}]`);
const EDGE_WS = new RegExp(`^[${WS}]|[${WS}]$`);
const LINE_STRIP = new RegExp(`[\\u0000-\\u001F\\u007F-\\u009F${BIDI}]`, 'g');
const BODY_STRIP = new RegExp(`[\\u0000-\\u0008\\u000B-\\u001F\\u007F-\\u009F${BIDI}]`, 'g');
const FORBIDDEN_SCHEMES = new Set(['javascript', 'vbscript', 'data']);

const ENCODER = new TextEncoder();
/** Keeps a leading U+FEFF: it is text here, not a byte order mark. */
const DECODER = new TextDecoder('utf-8', { ignoreBOM: true });

/** @param {string} s */
export const utf8Len = (s) => ENCODER.encode(s).byteLength;

/** @param {string} s */
export const hasVisibleContent = (s) => VISIBLE.test(s);

/**
 * `validate_identifier_bytes`: non-empty, `<= maxBytes`, no control / whitespace / Bidi /
 * zero-width characters.
 * @param {unknown} value
 * @param {number} maxBytes
 * @returns {value is string}
 */
export function isIdentifier(value, maxBytes) {
  return typeof value === 'string' && value.length > 0 && utf8Len(value) <= maxBytes && !IDENTIFIER_BAD.test(value);
}

/**
 * `is_valid_uri`: non-empty, `<= maxBytes`, no control / Bidi / zero-width characters, no edge
 * whitespace, no `javascript:` / `vbscript:` / `data:` scheme, and visible content.
 * @param {unknown} value
 * @param {number} maxBytes
 * @returns {value is string}
 */
export function isValidUri(value, maxBytes) {
  if (typeof value !== 'string' || value.length === 0 || utf8Len(value) > maxBytes) return false;
  if (URI_BAD.test(value) || EDGE_WS.test(value) || !hasVisibleContent(value)) return false;
  const colon = value.indexOf(':');
  return colon < 0 || !FORBIDDEN_SCHEMES.has(value.slice(0, colon).toLowerCase());
}

/**
 * `NUL`-free and `<= maxBytes` (the rule for free text fields).
 * @param {string} value
 * @param {number} maxBytes
 */
const isBoundedText = (value, maxBytes) => !value.includes('\u0000') && utf8Len(value) <= maxBytes;

/**
 * `validate_notification_attachment`: shared URI policy, a `file://` / `asset://` / `https://`
 * target naming a host (https) or path, and a visible, bounded MIME type.
 * @param {NotificationAttachment} att
 */
export function isValidAttachment(att) {
  if (!isValidUri(att.uri, NvNotificationsPolicy.maxNotificationAttachmentUriBytes)) return false;
  const prefix = ['file://', 'asset://', 'https://'].find((p) => att.uri.startsWith(p));
  if (!prefix) return false;
  const target = att.uri.slice(prefix.length);
  const named = prefix === 'https://' ? target.split(/[/?#]/, 1)[0] ?? '' : target.replace(/^\/+/, '');
  if (!hasVisibleContent(named)) return false;
  const mime = att.mimeType;
  return mime === null || (mime.length > 0 && utf8Len(mime) <= NvNotificationsPolicy.maxNotificationMimeTypeBytes && !URI_BAD.test(mime) && hasVisibleContent(mime));
}

/**
 * `validate_notification_action`.
 * @param {NotificationAction} a
 */
export function isValidAction(a) {
  if (!isIdentifier(a.id, NvNotificationsPolicy.maxNotificationActionIdBytes)) return false;
  if (!isBoundedText(a.label, NvNotificationsPolicy.maxNotificationActionLabelBytes) || !hasVisibleContent(a.label)) return false;
  for (const extra of [a.inputPlaceholder, a.submitLabel]) {
    if (extra !== null && !isBoundedText(extra, NvNotificationsPolicy.maxNotificationActionLabelBytes)) return false;
  }
  return a.kind !== ACTION_BUTTON || (a.inputPlaceholder === null && a.submitLabel === null);
}

/**
 * `validate_notification_data`.
 * @param {NotificationDataEntry[]} entries
 */
export function isValidData(entries) {
  return (
    entries.length <= NvNotificationsPolicy.maxNotificationDataEntries &&
    entries.every((e) => isIdentifier(e.key, NvNotificationsPolicy.maxNotificationDataKeyBytes) && isBoundedText(e.value, NvNotificationsPolicy.maxNotificationDataValueBytes))
  );
}

/** @param {unknown} v */
const isByte = (v) => Number.isInteger(v) && /** @type {number} */ (v) >= 0;

/**
 * `validate_notification_trigger` (plus integer checks a JS caller could violate).
 * @param {NotificationTrigger} t
 */
export function isValidTrigger(t) {
  const v = t.valueI64;
  if (typeof v !== 'bigint' || !isByte(t.hour) || !isByte(t.minute) || !isByte(t.weekday)) return false;
  const clock = t.hour <= 23 && t.minute <= 59;
  switch (t.kind) {
    case TriggerKind.Immediate:
      return true;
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
 * Validates `NotificationRequest.live` against the shared policy caps.
 * @param {LiveNotification} live
 */
export function isValidLive(live) {
  if (live.phase !== 0 && live.phase !== 1) return false;
  if (typeof live.rev !== 'bigint' || live.rev < 0n) return false;
  if (live.compactLabel !== null && !isBoundedText(live.compactLabel, NvNotificationsPolicy.maxNotificationLiveCompactLabelBytes)) {
    return false;
  }
  if (live.kind !== null && !isIdentifier(live.kind, NvNotificationsPolicy.maxNotificationIdBytes)) return false;
  if (live.stateBytes.byteLength > NvNotificationsPolicy.maxNotificationLiveStateBytes) return false;
  const p = live.progress;
  if (p !== null) {
    if (p.value !== null && (typeof p.value !== 'number' || !Number.isFinite(p.value) || p.value < 0 || p.value > 1)) {
      return false;
    }
    if (p.segments.length > NvNotificationsPolicy.maxNotificationLiveSegments) return false;
    if (p.milestones.length > NvNotificationsPolicy.maxNotificationLiveMilestones) return false;
    for (const m of p.milestones) {
      if (typeof m.position !== 'number' || !Number.isFinite(m.position) || m.position < 0 || m.position > 1) {
        return false;
      }
    }
  }
  return true;
}

/**
 * `validate_notification_request`: the reason `request` is invalid, or `null`.
 * @param {NotificationRequest} r
 * @returns {string | null}
 */
export function requestError(r) {
  if (!isIdentifier(r.id, NvNotificationsPolicy.maxNotificationIdBytes)) return 'Invalid notification id';
  if (!isBoundedText(r.title, NvNotificationsPolicy.maxNotificationTitleBytes) || !hasVisibleContent(r.title)) return 'Invalid notification title';
  if (!isBoundedText(r.body, NvNotificationsPolicy.maxNotificationBodyBytes)) return 'Invalid notification body';
  if (r.subtitle !== null && !isBoundedText(r.subtitle, NvNotificationsPolicy.maxNotificationSubtitleBytes)) return 'Invalid notification subtitle';
  if (r.tag !== null && !isIdentifier(r.tag, NvNotificationsPolicy.maxNotificationTagBytes)) return 'Invalid notification tag';
  if (r.channelId !== null && !isIdentifier(r.channelId, NvNotificationsPolicy.maxNotificationChannelIdBytes)) return 'Invalid notification channel id';
  if (r.url !== null && !isValidUri(r.url, NvNotificationsPolicy.maxNotificationUrlBytes)) return 'Invalid notification url';
  if (r.trigger !== null && !isValidTrigger(r.trigger)) return 'Invalid notification trigger';
  if (r.live !== null && r.live !== undefined && !isValidLive(r.live)) return 'Invalid live notification';
  if (r.actions.length > NvNotificationsPolicy.maxNotificationActions) return 'Too many notification actions';
  const ids = new Set();
  for (const a of r.actions) {
    if (!isValidAction(a) || ids.has(a.id)) return 'Invalid or duplicate notification action';
    ids.add(a.id);
  }
  if (r.attachments.length > NvNotificationsPolicy.maxNotificationAttachments || !r.attachments.every(isValidAttachment)) {
    return 'Invalid notification attachment';
  }
  if (!isValidData(r.data)) return 'Invalid notification data';
  return null;
}

/**
 * `validate_push_register_config`: the reason `config` is invalid, or `null`.
 * @param {PushRegisterConfig} c
 * @returns {string | null}
 */
export function pushConfigError(c) {
  const key = c.vapidPublicKey;
  if (key !== null && (key.length === 0 || utf8Len(key) > NvNotificationsPolicy.maxNotificationPushTokenBytes || URI_BAD.test(key) || !hasVisibleContent(key))) {
    return 'Invalid VAPID public key';
  }
  if (c.serviceWorkerPath !== null && !isValidUri(c.serviceWorkerPath, NvNotificationsPolicy.maxNotificationUrlBytes)) {
    return 'Invalid Service Worker path';
  }
  return null;
}

/**
 * `validate_notification_channel`: the reason `c` is invalid, or `null`.
 * @param {NotificationChannelSpec} c
 * @returns {string | null}
 */
export function channelError(c) {
  if (!isIdentifier(c.id, NvNotificationsPolicy.maxNotificationChannelIdBytes)) return 'Invalid channel id';
  if (!isBoundedText(c.name, NvNotificationsPolicy.maxNotificationChannelNameBytes) || !hasVisibleContent(c.name)) return 'Invalid channel name';
  if (c.description !== null && !isBoundedText(c.description, NvNotificationsPolicy.maxNotificationChannelDescBytes)) {
    return 'Invalid channel description';
  }
  if (c.groupId !== null && !isIdentifier(c.groupId, NvNotificationsPolicy.maxNotificationChannelIdBytes)) return 'Invalid channel group id';
  return null;
}

/**
 * Cuts `s` to at most `maxBytes` UTF-8 bytes on a code point boundary (lone surrogates become
 * U+FFFD, as in the Rust `String` the text ends up in; a real trailing U+FFFD stays).
 * @param {string} s
 * @param {number} maxBytes
 */
function truncateUtf8(s, maxBytes) {
  const bytes = ENCODER.encode(s);
  let end = Math.min(bytes.length, maxBytes);
  while (end > 0 && end < bytes.length && ((bytes[end] ?? 0) & 0xc0) === 0x80) end -= 1;
  return DECODER.decode(bytes.subarray(0, end));
}

/**
 * `sanitize_single_line` + truncation for untrusted text: `null` unless a non-empty string with
 * visible content remains.
 * @param {unknown} value
 * @param {number} maxBytes
 * @returns {string | null}
 */
export function singleLine(value, maxBytes) {
  if (typeof value !== 'string') return null;
  const clean = truncateUtf8(value.replace(LINE_STRIP, ''), maxBytes);
  return hasVisibleContent(clean) ? clean : null;
}

/**
 * `sanitize_body` (keeps `\n` / `\t`) + truncation for untrusted text; `null` without content.
 * @param {unknown} value
 * @param {number} maxBytes
 * @returns {string | null}
 */
export function bodyText(value, maxBytes) {
  if (typeof value !== 'string') return null;
  const clean = truncateUtf8(value.replace(BODY_STRIP, ''), maxBytes);
  return hasVisibleContent(clean) ? clean : null;
}

/**
 * An inline reply the browser delivered (`NotificationEvent.reply`): `sanitize_body` and cut to
 * the shared reply cap like every other host (an empty submission stays empty); `null` when it
 * is not text.
 * @param {unknown} value
 * @returns {string | null}
 */
export function replyTextOf(value) {
  if (typeof value !== 'string') return null;
  return truncateUtf8(value.replace(BODY_STRIP, ''), NvNotificationsPolicy.maxNotificationReplyBytes);
}

/**
 * Key-value metadata from an array of `{ key, value }` or a plain object: invalid keys are
 * skipped, values sanitized and bounded (non-string values JSON-encoded when possible).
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
  for (const [key, v] of pairs) {
    if (out.length >= NvNotificationsPolicy.maxNotificationDataEntries) break;
    if (!isIdentifier(key, NvNotificationsPolicy.maxNotificationDataKeyBytes)) continue;
    let text = '';
    if (typeof v === 'string') text = v;
    else if (v !== null && v !== undefined) {
      try {
        text = JSON.stringify(v) ?? '';
      } catch {
        // BigInt and cyclic values have no JSON form.
      }
    }
    out.push({ key, value: bodyText(text, NvNotificationsPolicy.maxNotificationDataValueBytes) ?? '' });
  }
  return out;
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
