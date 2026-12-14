/// Web-safe (zero `dart:ffi`) Notifications v2 policy validation and control-character
/// sanitization, mirroring `nativeview_notifications::contract` rule-for-rule.
library;

import 'package:nativeview_host/nativeview_host.dart';

import 'notifications_hybrid_types.generated.dart';
import 'nv_notifications_policy.generated.dart';

const int _maxU32 = 0xFFFFFFFF;

bool _isAsciiControl(int cp) => cp < 0x20 || cp == 0x7F;

bool _isBodyDisallowedControl(int cp) => (cp < 0x20 && cp != 0x0A && cp != 0x09) || cp == 0x7F;

bool _isUnicodeControl(int cp) => cp <= 0x001F || (cp >= 0x007F && cp <= 0x009F);

bool _isDisallowedControlOrBidi(int cp) =>
    (cp >= 0x0080 && cp <= 0x009F) ||
    cp == 0x061C ||
    (cp >= 0x200E && cp <= 0x200F) ||
    (cp >= 0x2028 && cp <= 0x202E) ||
    (cp >= 0x2066 && cp <= 0x2069);

bool _isZeroWidthInvisible(int cp) =>
    cp == 0x00AD ||
    cp == 0x034F ||
    cp == 0x180E ||
    (cp >= 0x200B && cp <= 0x200D) ||
    cp == 0x2060 ||
    cp == 0xFEFF;

bool _isUnicodeWhitespace(int cp) =>
    (cp >= 0x0009 && cp <= 0x000D) ||
    cp == 0x0020 ||
    cp == 0x0085 ||
    cp == 0x00A0 ||
    cp == 0x1680 ||
    (cp >= 0x2000 && cp <= 0x200A) ||
    cp == 0x2028 ||
    cp == 0x2029 ||
    cp == 0x202F ||
    cp == 0x205F ||
    cp == 0x3000;

bool _isInvisible(int cp) =>
    _isUnicodeControl(cp) ||
    _isUnicodeWhitespace(cp) ||
    _isDisallowedControlOrBidi(cp) ||
    _isZeroWidthInvisible(cp);

bool _hasVisibleContent(String value) => value.runes.any((cp) => !_isInvisible(cp));

bool _hasDisallowedUriChars(String value) => value.runes.any(
      (cp) => _isUnicodeControl(cp) || _isDisallowedControlOrBidi(cp) || _isZeroWidthInvisible(cp),
    );

bool _isForbiddenUriScheme(String uri) {
  final colon = uri.indexOf(':');
  if (colon < 0) return false;
  final scheme = uri.substring(0, colon).toLowerCase();
  return scheme == 'javascript' || scheme == 'vbscript' || scheme == 'data';
}

/// `true` when [value] starts or ends with ASCII or Unicode whitespace (e.g. a `' javascript:'` or
/// `'\u00A0vbscript:'` prefix hiding a forbidden scheme).
bool _hasEdgeWhitespace(String value) =>
    value.isNotEmpty &&
    (_isUnicodeWhitespace(value.codeUnitAt(0)) ||
        _isUnicodeWhitespace(value.codeUnitAt(value.length - 1)));

/// UTF-8 byte length of [value] computed over UTF-16 code units without allocating, or `-1` when
/// [value] contains an unpaired surrogate (which a Rust `&str` can never hold).
int _utf8LenStrict(String value) {
  var bytes = 0;
  final n = value.length;
  for (var i = 0; i < n; i++) {
    final c = value.codeUnitAt(i);
    if (c < 0x80) {
      bytes += 1;
    } else if (c < 0x800) {
      bytes += 2;
    } else if (c >= 0xD800 && c <= 0xDBFF) {
      if (i + 1 >= n) return -1;
      final low = value.codeUnitAt(i + 1);
      if (low < 0xDC00 || low > 0xDFFF) return -1;
      bytes += 4;
      i++;
    } else if (c >= 0xDC00 && c <= 0xDFFF) {
      return -1;
    } else {
      bytes += 3;
    }
  }
  return bytes;
}

/// `true` when [value] is well-formed UTF-16 and its UTF-8 length is within `min..=max` bytes.
bool _utf8LenWithin(String value, int min, int max) {
  final len = _utf8LenStrict(value);
  return len >= min && len <= max;
}

Never _invalid(String message) =>
    throw DirectException(ModStatus.invalidArg.code, 'notification $message');

String _sanitize(String input, {required bool allowBodyBreaks}) {
  bool drop(int cp) => cp < 0x80
      ? (allowBodyBreaks ? _isBodyDisallowedControl(cp) : _isAsciiControl(cp))
      : _isDisallowedControlOrBidi(cp);
  if (!input.runes.any(drop)) return input;
  final buf = StringBuffer();
  for (final cp in input.runes) {
    if (!drop(cp)) buf.writeCharCode(cp);
  }
  return buf.toString();
}

/// Strips ASCII/C1 control, Bidi override/isolate/mark, and line/paragraph separator characters
/// from single-line text (titles, subtitles, action labels, channel names).
String sanitizeSingleLine(String input) => _sanitize(input, allowBodyBreaks: false);

/// Like [sanitizeSingleLine] but preserves `\n` and `\t` (bodies, reply text, metadata values).
String sanitizeBody(String input) => _sanitize(input, allowBodyBreaks: true);

String? _sanitizeOptionalLine(String? input) {
  if (input == null) return null;
  final clean = sanitizeSingleLine(input);
  return _hasVisibleContent(clean) ? clean : null;
}

void _validateIdentifier(String value, int maxBytes, String label) {
  if (!_utf8LenWithin(value, 1, maxBytes)) {
    _invalid('$label must be 1..=$maxBytes well-formed UTF-8 bytes');
  }
  if (value.runes.any(_isInvisible)) {
    _invalid('$label must not contain whitespace, control, or invisible characters');
  }
}

void _validateText(String value, int maxBytes, String label, {bool requireVisible = false}) {
  if (!_utf8LenWithin(value, 0, maxBytes) ||
      value.contains('\u0000') ||
      (requireVisible && !_hasVisibleContent(value))) {
    _invalid(
      '$label must be <=$maxBytes well-formed UTF-8 bytes'
      '${requireVisible ? ' with visible content' : ''} and no NUL bytes',
    );
  }
}

/// Shared URI policy for deep-link URLs, attachment URIs, and Service Worker paths (mirrors Rust
/// `is_valid_uri`).
void _validateUri(String uri, int maxBytes, String label) {
  if (!_utf8LenWithin(uri, 1, maxBytes) ||
      _hasDisallowedUriChars(uri) ||
      _hasEdgeWhitespace(uri) ||
      _isForbiddenUriScheme(uri) ||
      !_hasVisibleContent(uri)) {
    _invalid('$label must be a 1..=$maxBytes byte URI without control characters, '
        'leading/trailing whitespace, or javascript:/vbscript:/data: schemes');
  }
}

/// `true` when an allowed attachment URI names a real resource: `https://` needs a non-empty host,
/// `file://` / `asset://` need a non-empty path after leading slashes.
bool _hasAttachmentTarget(String uri) {
  const https = 'https://';
  if (uri.startsWith(https)) {
    var end = https.length;
    while (end < uri.length) {
      final c = uri.codeUnitAt(end);
      if (c == 0x2F || c == 0x3F || c == 0x23) break; // '/', '?', '#'
      end++;
    }
    return _hasVisibleContent(uri.substring(https.length, end));
  }
  for (final prefix in const ['file://', 'asset://']) {
    if (uri.startsWith(prefix)) {
      var start = prefix.length;
      while (start < uri.length && uri.codeUnitAt(start) == 0x2F) {
        start++;
      }
      return _hasVisibleContent(uri.substring(start));
    }
  }
  return false;
}

/// Validates a notification identifier (`id`) against [NvNotificationsPolicy].
void validateNotificationId(String id) =>
    _validateIdentifier(id, NvNotificationsPolicy.maxNotificationIdBytes, 'id');

/// Validates a notification grouping tag (`tag`) against [NvNotificationsPolicy].
void validateNotificationTag(String tag) =>
    _validateIdentifier(tag, NvNotificationsPolicy.maxNotificationTagBytes, 'tag');

/// Validates a custom notification channel identifier against [NvNotificationsPolicy].
void validateNotificationChannelId(String id) =>
    _validateIdentifier(id, NvNotificationsPolicy.maxNotificationChannelIdBytes, 'channel id');

/// Validates an action identifier (`NotificationAction.id`) against [NvNotificationsPolicy].
void validateNotificationActionId(String id) =>
    _validateIdentifier(id, NvNotificationsPolicy.maxNotificationActionIdBytes, 'action id');

/// Validates a deep-link URL (relative path or explicit scheme, no script/data schemes).
void validateNotificationUrl(String url) =>
    _validateUri(url, NvNotificationsPolicy.maxNotificationUrlBytes, 'url');

/// Validates an optional badge count against the `u32` ABI range.
void validateNotificationBadge(int? count) {
  if (count != null && (count < 0 || count > _maxU32)) {
    _invalid('badge must be in 0..=$_maxU32');
  }
}

bool _isTimeOfDay(int hour, int minute) => hour >= 0 && hour <= 23 && minute >= 0 && minute <= 59;

/// Validates a delivery [NotificationTrigger] schedule.
void validateNotificationTrigger(NotificationTrigger trigger) {
  // `hour` / `minute` / `weekday` are `u8` on the wire: out-of-range Dart ints cannot be encoded.
  bool isU8(int v) => v >= 0 && v <= 0xFF;
  if (!isU8(trigger.hour) || !isU8(trigger.minute) || !isU8(trigger.weekday)) {
    _invalid('trigger hour, minute, and weekday must be in 0..=255');
  }
  final ok = switch (trigger.kind) {
    NotificationTriggerKind.immediate => true,
    // Apple `UNTimeIntervalNotificationTrigger` requires >= 60s when repeating.
    NotificationTriggerKind.delaySeconds =>
      trigger.valueI64 > 0 && (!trigger.repeats || trigger.valueI64 >= 60),
    NotificationTriggerKind.unixTimestampMs => trigger.valueI64 > 0 && !trigger.repeats,
    NotificationTriggerKind.calendarDaily => _isTimeOfDay(trigger.hour, trigger.minute),
    NotificationTriggerKind.calendarWeekly => _isTimeOfDay(trigger.hour, trigger.minute) &&
        trigger.weekday >= 1 &&
        trigger.weekday <= 7,
  };
  if (!ok) _invalid('trigger ${trigger.kind.name} has out-of-range fields');
}

/// Validates a single interactive [NotificationAction].
void validateNotificationAction(NotificationAction action) {
  validateNotificationActionId(action.id);
  const maxLabel = NvNotificationsPolicy.maxNotificationActionLabelBytes;
  _validateText(action.label, maxLabel, 'action label', requireVisible: true);
  if (action.inputPlaceholder case final ph?) {
    _validateText(ph, maxLabel, 'action input placeholder');
  }
  if (action.submitLabel case final submit?) {
    _validateText(submit, maxLabel, 'action submit label');
  }
  if (action.kind == NotificationActionKind.button &&
      (action.inputPlaceholder != null || action.submitLabel != null)) {
    _invalid('button action must not set inputPlaceholder or submitLabel');
  }
}

/// Validates a media [NotificationAttachment] (`file://`, `asset://`, or `https://` with a
/// non-empty host or path).
void validateNotificationAttachment(NotificationAttachment attachment) {
  final uri = attachment.uri;
  _validateUri(uri, NvNotificationsPolicy.maxNotificationAttachmentUriBytes, 'attachment uri');
  if (!_hasAttachmentTarget(uri)) {
    _invalid('attachment uri must be file://<path>, asset://<path>, or https://<host>');
  }
  if (attachment.mimeType case final mime?) {
    const maxMime = NvNotificationsPolicy.maxNotificationMimeTypeBytes;
    if (!_utf8LenWithin(mime, 1, maxMime) ||
        _hasDisallowedUriChars(mime) ||
        !_hasVisibleContent(mime)) {
      _invalid('attachment mimeType must be 1..=$maxMime visible bytes without control characters');
    }
  }
}

/// Validates bounded key-value metadata entries.
void validateNotificationData(List<NotificationDataEntry> entries) {
  const maxEntries = NvNotificationsPolicy.maxNotificationDataEntries;
  if (entries.length > maxEntries) _invalid('data must contain at most $maxEntries entries');
  for (final entry in entries) {
    _validateIdentifier(entry.key, NvNotificationsPolicy.maxNotificationDataKeyBytes, 'data key');
    _validateText(entry.value, NvNotificationsPolicy.maxNotificationDataValueBytes, 'data value');
  }
}

/// Validates an inline reply text payload.
void validateNotificationReply(String reply) =>
    _validateText(reply, NvNotificationsPolicy.maxNotificationReplyBytes, 'reply');

/// Validates an inbound remote [PushMessageRecord] (`id`, optional `title`/`body`/`url`, `data`).
void validatePushMessage(PushMessageRecord message) {
  validateNotificationId(message.id);
  if (message.title case final title?) {
    _validateText(title, NvNotificationsPolicy.maxNotificationTitleBytes, 'push title');
  }
  if (message.body case final body?) {
    _validateText(body, NvNotificationsPolicy.maxNotificationBodyBytes, 'push body');
  }
  if (message.url case final url?) validateNotificationUrl(url);
  validateNotificationData(message.data);
}

/// Validates a [NotificationEventRecord] produced by a host: a valid `id`, and action, reply, url,
/// and metadata fields that are well-formed and present only on the kinds that carry them
/// (dismissals carry the id only and are never `foreground`, body clicks always are; `replyText`
/// belongs to replies).
void validateNotificationEvent(NotificationEventRecord event) {
  validateNotificationId(event.id);
  final isDismiss = event.kind == NotificationEventKind.dismissed;
  if (event.actionId case final actionId?) {
    if (isDismiss) _invalid('dismiss event must not carry actionId');
    validateNotificationActionId(actionId);
  }
  if (event.actionIndex case final index?) {
    if (isDismiss || index < 0 || index >= NvNotificationsPolicy.maxNotificationActions) {
      _invalid('event actionIndex $index is out of range');
    }
  }
  if (event.replyText case final reply?) {
    if (event.kind != NotificationEventKind.replied) _invalid('only reply events carry replyText');
    validateNotificationReply(reply);
  }
  if (event.url case final url?) {
    if (isDismiss) _invalid('dismiss event must not carry url');
    validateNotificationUrl(url);
  }
  if (isDismiss && event.data.isNotEmpty) _invalid('dismiss event must not carry data');
  if (isDismiss && event.foreground) _invalid('dismiss event must not be foreground');
  if (event.kind == NotificationEventKind.clicked &&
      event.actionId == null &&
      event.actionIndex == null &&
      !event.foreground) {
    _invalid('body click event must be foreground');
  }
  validateNotificationData(event.data);
}

/// Validates a [PushRegistration] reported by a host (non-empty bounded token without control
/// characters; Web Push keys likewise when present).
void validatePushRegistration(PushRegistration registration) {
  void key(String value, String label) {
    if (!_utf8LenWithin(value, 1, NvNotificationsPolicy.maxNotificationPushTokenBytes) ||
        _hasDisallowedUriChars(value) ||
        !_hasVisibleContent(value)) {
      _invalid('push $label is invalid');
    }
  }

  key(registration.token, 'token');
  if (registration.webPushP256dh case final p256dh?) key(p256dh, 'p256dh');
  if (registration.webPushAuth case final auth?) key(auth, 'auth');
}

/// Validates a [PendingNotificationInfo] reported by a host.
void validatePendingNotification(PendingNotificationInfo info) {
  validateNotificationId(info.id);
  _validateText(info.title, NvNotificationsPolicy.maxNotificationTitleBytes, 'pending title');
  if (info.channelId case final channelId?) validateNotificationChannelId(channelId);
  if (info.nextFireUnixMs case final next? when next < 0) {
    _invalid('pending nextFireUnixMs must not be negative');
  }
}

/// Validates a [NotificationChannelSpec].
void validateNotificationChannel(NotificationChannelSpec channel) {
  validateNotificationChannelId(channel.id);
  _validateText(
    channel.name,
    NvNotificationsPolicy.maxNotificationChannelNameBytes,
    'channel name',
    requireVisible: true,
  );
  if (channel.description case final desc?) {
    _validateText(desc, NvNotificationsPolicy.maxNotificationChannelDescBytes, 'channel description');
  }
  if (channel.groupId case final group?) {
    validateNotificationChannelId(group);
  }
}

/// Validates a [PushRegisterConfig].
void validatePushRegisterConfig(PushRegisterConfig config) {
  if (config.vapidPublicKey case final vapid?) {
    if (!_utf8LenWithin(vapid, 1, NvNotificationsPolicy.maxNotificationPushTokenBytes) ||
        _hasDisallowedUriChars(vapid) ||
        !_hasVisibleContent(vapid)) {
      _invalid('vapidPublicKey is invalid');
    }
  }
  if (config.serviceWorkerPath case final sw?) {
    _validateUri(sw, NvNotificationsPolicy.maxNotificationUrlBytes, 'serviceWorkerPath');
  }
}

/// Validates a [LiveNotification] descriptor against [NvNotificationsPolicy].
void validateLiveNotification(LiveNotification live) {
  if (live.rev < 0) _invalid('live rev must be non-negative');
  if (live.compactLabel case final label?) {
    _validateText(label, NvNotificationsPolicy.maxNotificationLiveCompactLabelBytes, 'live compactLabel');
  }
  if (live.kind case final kind?) {
    _validateIdentifier(kind, NvNotificationsPolicy.maxNotificationIdBytes, 'live kind');
  }
  const maxState = NvNotificationsPolicy.maxNotificationLiveStateBytes;
  if (live.stateBytes.length > maxState) {
    _invalid('live stateBytes must be <=$maxState bytes');
  }
  if (live.progress case final p?) {
    if (p.value case final v? when !v.isFinite || v < 0.0 || v > 1.0) {
      _invalid('live progress value must be in 0.0..=1.0');
    }
    const maxSeg = NvNotificationsPolicy.maxNotificationLiveSegments;
    if (p.segments.length > maxSeg) {
      _invalid('live progress segments must contain at most $maxSeg entries');
    }
    const maxMs = NvNotificationsPolicy.maxNotificationLiveMilestones;
    if (p.milestones.length > maxMs) {
      _invalid('live progress milestones must contain at most $maxMs entries');
    }
    for (final m in p.milestones) {
      if (!m.position.isFinite || m.position < 0.0 || m.position > 1.0) {
        _invalid('live milestone position must be in 0.0..=1.0');
      }
    }
  }
}

/// Validates a [NotificationRequest] against [NvNotificationsPolicy] and the shared contract.
void validateNotificationRequest(NotificationRequest request) {
  validateNotificationId(request.id);
  _validateText(
    request.title,
    NvNotificationsPolicy.maxNotificationTitleBytes,
    'title',
    requireVisible: true,
  );
  _validateText(request.body, NvNotificationsPolicy.maxNotificationBodyBytes, 'body');
  if (request.subtitle case final sub?) {
    _validateText(sub, NvNotificationsPolicy.maxNotificationSubtitleBytes, 'subtitle');
  }
  if (request.tag case final tag?) validateNotificationTag(tag);
  if (request.channelId case final channelId?) validateNotificationChannelId(channelId);
  validateNotificationBadge(request.badge);
  if (request.url case final url?) validateNotificationUrl(url);
  if (request.trigger case final trigger?) validateNotificationTrigger(trigger);

  const maxActions = NvNotificationsPolicy.maxNotificationActions;
  if (request.actions.length > maxActions) {
    _invalid('actions must contain at most $maxActions entries');
  }
  for (var i = 0; i < request.actions.length; i++) {
    final action = request.actions[i];
    validateNotificationAction(action);
    for (var j = 0; j < i; j++) {
      if (request.actions[j].id == action.id) _invalid('action id "${action.id}" is duplicated');
    }
  }

  const maxAttachments = NvNotificationsPolicy.maxNotificationAttachments;
  if (request.attachments.length > maxAttachments) {
    _invalid('attachments must contain at most $maxAttachments entries');
  }
  request.attachments.forEach(validateNotificationAttachment);
  validateNotificationData(request.data);
  if (request.live case final live?) validateLiveNotification(live);
}

LiveNotification? _sanitizeLive(LiveNotification? live) {
  if (live == null) return null;
  return LiveNotification(
    phase: live.phase,
    rev: live.rev,
    compactLabel: _sanitizeOptionalLine(live.compactLabel),
    progress: live.progress,
    timer: live.timer,
    staleAfterEpochS: live.staleAfterEpochS,
    dismissAfterEpochS: live.dismissAfterEpochS,
    kind: live.kind,
    stateBytes: live.stateBytes,
  );
}

/// Validates [request] and strips disallowed control/Bidi characters, normalizing blank
/// subtitles, input placeholders, and submit labels to `null`.
NotificationRequest sanitizeNotificationRequest(NotificationRequest request) {
  validateNotificationRequest(request);
  return NotificationRequest(
    id: request.id,
    title: sanitizeSingleLine(request.title),
    body: sanitizeBody(request.body),
    subtitle: _sanitizeOptionalLine(request.subtitle),
    tag: request.tag,
    channelId: request.channelId,
    urgency: request.urgency,
    silent: request.silent,
    badge: request.badge,
    url: request.url,
    trigger: request.trigger,
    actions: List<NotificationAction>.unmodifiable(
      request.actions.map(
        (a) => NotificationAction(
          id: a.id,
          label: sanitizeSingleLine(a.label),
          kind: a.kind,
          destructive: a.destructive,
          foreground: a.foreground,
          inputPlaceholder: _sanitizeOptionalLine(a.inputPlaceholder),
          submitLabel: _sanitizeOptionalLine(a.submitLabel),
        ),
      ),
    ),
    attachments: List<NotificationAttachment>.unmodifiable(request.attachments),
    data: List<NotificationDataEntry>.unmodifiable(
      request.data.map((e) => NotificationDataEntry(key: e.key, value: sanitizeBody(e.value))),
    ),
    live: _sanitizeLive(request.live),
  );
}

/// Validates and sanitizes a [NotificationChannelSpec].
NotificationChannelSpec sanitizeNotificationChannel(NotificationChannelSpec channel) {
  validateNotificationChannel(channel);
  return NotificationChannelSpec(
    id: channel.id,
    name: sanitizeSingleLine(channel.name),
    description: _sanitizeOptionalLine(channel.description),
    urgency: channel.urgency,
    silent: channel.silent,
    vibration: channel.vibration,
    showBadge: channel.showBadge,
    groupId: channel.groupId,
  );
}
