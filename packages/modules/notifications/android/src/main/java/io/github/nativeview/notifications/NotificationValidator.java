package io.github.nativeview.notifications;

import io.github.nativeview.notifications.generated.NvNotificationsPolicy;

import java.util.ArrayList;
import java.util.List;

/**
 * Single-source validation and control-character sanitization matching
 * {@code nativeview_notifications::validate} and generated {@link NvNotificationsPolicy} caps.
 *
 * Shared by {@link NativeNotificationsHost}, {@code AndroidNotificationsHost}, and
 * {@code NotificationsFlutterPlugin}.
 */
public final class NotificationValidator {
    private NotificationValidator() {}

    private static boolean isAsciiControl(int cp) {
        return cp < 0x20 || cp == 0x7F;
    }

    private static boolean isBodyDisallowedControl(int cp) {
        return (cp < 0x20 && cp != '\n' && cp != '\t') || cp == 0x7F;
    }

    private static boolean isUnicodeControl(int cp) {
        return cp <= 0x001F || (cp >= 0x007F && cp <= 0x009F);
    }

    private static boolean isUnicodeDisallowedControlOrBidi(int cp) {
        return (cp >= 0x0080 && cp <= 0x009F)
                || cp == 0x061C
                || (cp >= 0x200E && cp <= 0x200F)
                || (cp >= 0x2028 && cp <= 0x202E)
                || (cp >= 0x2066 && cp <= 0x2069);
    }

    private static boolean isZeroWidthOrInvisible(int cp) {
        return cp == 0x00AD
                || cp == 0x034F
                || cp == 0x180E
                || (cp >= 0x200B && cp <= 0x200D)
                || cp == 0x2060
                || cp == 0xFEFF;
    }

    /** Exact Unicode {@code White_Space} property matching Rust {@code char::is_whitespace}. */
    private static boolean isUnicodeWhitespace(int cp) {
        return (cp >= 0x0009 && cp <= 0x000D)
                || cp == 0x0020
                || cp == 0x0085
                || cp == 0x00A0
                || cp == 0x1680
                || (cp >= 0x2000 && cp <= 0x200A)
                || cp == 0x2028
                || cp == 0x2029
                || cp == 0x202F
                || cp == 0x205F
                || cp == 0x3000;
    }

    private static boolean isInvisible(int cp) {
        return isUnicodeControl(cp)
                || isUnicodeWhitespace(cp)
                || isUnicodeDisallowedControlOrBidi(cp)
                || isZeroWidthOrInvisible(cp);
    }

    /**
     * Returns UTF-8 byte length without allocating, or {@code -1} if {@code s} contains an
     * unpaired UTF-16 surrogate.
     */
    public static int utf8ByteLengthStrict(String s) {
        int bytes = 0;
        final int len = s.length();
        for (int i = 0; i < len; ) {
            final int cp = s.codePointAt(i);
            if (cp >= 0xD800 && cp <= 0xDFFF) return -1;
            bytes += cp < 0x80 ? 1 : cp < 0x800 ? 2 : cp < 0x10000 ? 3 : 4;
            i += Character.charCount(cp);
        }
        return bytes;
    }

    public static boolean isValidIdentifier(String value, int maxBytes) {
        if (value == null || value.isEmpty()) return false;
        final int utf8Len = utf8ByteLengthStrict(value);
        if (utf8Len <= 0 || utf8Len > maxBytes) return false;
        final int len = value.length();
        for (int i = 0; i < len; ) {
            final int cp = value.codePointAt(i);
            i += Character.charCount(cp);
            if (isInvisible(cp)) return false;
        }
        return true;
    }

    public static boolean isValidId(String id) {
        return isValidIdentifier(id, NvNotificationsPolicy.MAX_NOTIFICATION_ID_BYTES);
    }

    public static boolean isValidTag(String tag) {
        return isValidIdentifier(tag, NvNotificationsPolicy.MAX_NOTIFICATION_TAG_BYTES);
    }

    public static boolean isValidActionId(String actionId) {
        return isValidIdentifier(actionId, NvNotificationsPolicy.MAX_NOTIFICATION_ACTION_ID_BYTES);
    }

    public static boolean isValidChannelId(String channelId) {
        return isValidIdentifier(channelId, NvNotificationsPolicy.MAX_NOTIFICATION_CHANNEL_ID_BYTES);
    }

    public static boolean isValidDataKey(String key) {
        return isValidIdentifier(key, NvNotificationsPolicy.MAX_NOTIFICATION_DATA_KEY_BYTES);
    }

    public static boolean hasVisibleContent(String value) {
        if (value == null || value.isEmpty()) return false;
        final int len = value.length();
        for (int i = 0; i < len; ) {
            final int cp = value.codePointAt(i);
            i += Character.charCount(cp);
            if (cp >= 0xD800 && cp <= 0xDFFF || cp == 0) return false;
            if (!isInvisible(cp)) return true;
        }
        return false;
    }

    /** Bounded, NUL-free text; {@code null} passes unless {@code requireVisible}. */
    static boolean validateText(String value, int maxBytes, boolean requireVisible) {
        if (value == null) return !requireVisible;
        final int utf8Len = utf8ByteLengthStrict(value);
        if (utf8Len < 0 || utf8Len > maxBytes) return false;
        if (value.indexOf('\0') >= 0) return false;
        return !requireVisible || hasVisibleContent(value);
    }

    private static boolean hasDisallowedUriChars(String value) {
        final int len = value.length();
        for (int i = 0; i < len; ) {
            final int cp = value.codePointAt(i);
            i += Character.charCount(cp);
            if (isUnicodeControl(cp) || isUnicodeDisallowedControlOrBidi(cp) || isZeroWidthOrInvisible(cp)) {
                return true;
            }
        }
        return false;
    }

    private static boolean isForbiddenUriScheme(String uri) {
        final int colon = uri.indexOf(':');
        if (colon < 0) return false;
        final String scheme = uri.substring(0, colon);
        return scheme.equalsIgnoreCase("javascript")
                || scheme.equalsIgnoreCase("vbscript")
                || scheme.equalsIgnoreCase("data");
    }

    /** Leading or trailing ASCII / Unicode whitespace (would hide a forbidden scheme). */
    private static boolean hasEdgeWhitespace(String value) {
        final int first = value.codePointAt(0);
        final int last = value.codePointBefore(value.length());
        return isUnicodeWhitespace(first) || isUnicodeWhitespace(last);
    }

    /** Shared URI policy mirroring Rust {@code is_valid_uri}. */
    private static boolean isValidUri(String uri, int maxBytes) {
        if (uri == null || uri.isEmpty()) return false;
        final int utf8Len = utf8ByteLengthStrict(uri);
        return utf8Len > 0
                && utf8Len <= maxBytes
                && !hasDisallowedUriChars(uri)
                && !hasEdgeWhitespace(uri)
                && !isForbiddenUriScheme(uri)
                && hasVisibleContent(uri);
    }

    /** Mirrors {@code validate_notification_url}. */
    public static boolean isValidUrl(String url) {
        return isValidUri(url, NvNotificationsPolicy.MAX_NOTIFICATION_URL_BYTES);
    }

    /**
     * Mirrors Rust {@code is_valid_attachment_target}: {@code https://} needs a non-empty host,
     * {@code file://} / {@code asset://} a non-empty path after leading slashes.
     */
    private static boolean isValidAttachmentTarget(String uri) {
        final String[] prefixes = { "file://", "asset://", "https://" };
        for (String prefix : prefixes) {
            if (!uri.startsWith(prefix)) continue;
            final String target = uri.substring(prefix.length());
            if (prefix.equals("https://")) {
                int hostEnd = target.length();
                for (int i = 0; i < target.length(); i++) {
                    final char ch = target.charAt(i);
                    if (ch == '/' || ch == '?' || ch == '#') {
                        hostEnd = i;
                        break;
                    }
                }
                return hasVisibleContent(target.substring(0, hostEnd));
            }
            int start = 0;
            while (start < target.length() && target.charAt(start) == '/') start++;
            return hasVisibleContent(target.substring(start));
        }
        return false;
    }

    /** Mirrors {@code validate_notification_attachment}. */
    public static boolean isValidAttachment(NotificationContent.Attachment att) {
        if (att == null || !isValidUri(att.uri, NvNotificationsPolicy.MAX_NOTIFICATION_ATTACHMENT_URI_BYTES)) {
            return false;
        }
        if (att.kind < NotificationContent.ATTACHMENT_IMAGE || att.kind > NotificationContent.ATTACHMENT_VIDEO) {
            return false;
        }
        if (!isValidAttachmentTarget(att.uri)) return false;
        if (att.mimeType == null) return true;
        final int mimeLen = utf8ByteLengthStrict(att.mimeType);
        return mimeLen > 0
                && mimeLen <= NvNotificationsPolicy.MAX_NOTIFICATION_MIME_TYPE_BYTES
                && !hasDisallowedUriChars(att.mimeType)
                && hasVisibleContent(att.mimeType);
    }

    /** Mirrors {@code validate_push_register_config}. */
    public static boolean isValidPushRegisterConfig(String vapidPublicKey, String serviceWorkerPath) {
        if (vapidPublicKey != null) {
            final int len = utf8ByteLengthStrict(vapidPublicKey);
            if (len <= 0
                    || len > NvNotificationsPolicy.MAX_NOTIFICATION_PUSH_TOKEN_BYTES
                    || hasDisallowedUriChars(vapidPublicKey)
                    || !hasVisibleContent(vapidPublicKey)) {
                return false;
            }
        }
        return serviceWorkerPath == null
                || isValidUri(serviceWorkerPath, NvNotificationsPolicy.MAX_NOTIFICATION_URL_BYTES);
    }

    /** Mirrors {@code validate_notification_trigger}. */
    public static boolean isValidTrigger(NotificationContent.Trigger t) {
        if (t == null) return true;
        switch (t.kind) {
            case NotificationContent.TRIGGER_IMMEDIATE:
                return true;
            case NotificationContent.TRIGGER_DELAY_SECONDS:
                // Apple `UNTimeIntervalNotificationTrigger` requires >= 60s when repeating.
                return t.valueI64 > 0 && (!t.repeats || t.valueI64 >= 60);
            case NotificationContent.TRIGGER_UNIX_TIMESTAMP_MS:
                return t.valueI64 > 0 && !t.repeats;
            case NotificationContent.TRIGGER_CALENDAR_DAILY:
                return isValidClock(t);
            case NotificationContent.TRIGGER_CALENDAR_WEEKLY:
                return isValidClock(t) && t.weekday >= 1 && t.weekday <= 7;
            default:
                return false;
        }
    }

    private static boolean isValidClock(NotificationContent.Trigger t) {
        return t.hour >= 0 && t.hour <= 23 && t.minute >= 0 && t.minute <= 59;
    }

    /**
     * Validates one action against {@code validate_notification_action}: identifier rules for
     * {@code id}, visible bounded {@code label}, bounded optional input texts, and no input texts on
     * plain buttons.
     */
    public static boolean isValidAction(NotificationContent.Action action) {
        final int max = NvNotificationsPolicy.MAX_NOTIFICATION_ACTION_LABEL_BYTES;
        if (action == null || !isValidActionId(action.id)) return false;
        if (action.kind != NotificationContent.ACTION_KIND_BUTTON
                && action.kind != NotificationContent.ACTION_KIND_TEXT_INPUT) {
            return false;
        }
        if (!validateText(action.label, max, true)
                || !validateText(action.inputPlaceholder, max, false)
                || !validateText(action.submitLabel, max, false)) {
            return false;
        }
        return action.kind != NotificationContent.ACTION_KIND_BUTTON
                || (action.inputPlaceholder == null && action.submitLabel == null);
    }

    /** Mirrors {@code validate_notification_data}. */
    public static boolean isValidData(List<NotificationContent.DataEntry> entries) {
        if (entries == null) return true;
        if (entries.size() > NvNotificationsPolicy.MAX_NOTIFICATION_DATA_ENTRIES) return false;
        for (NotificationContent.DataEntry e : entries) {
            if (e == null || !isValidDataKey(e.key)) return false;
            if (e.value == null
                    || !validateText(e.value, NvNotificationsPolicy.MAX_NOTIFICATION_DATA_VALUE_BYTES, false)) {
                return false;
            }
        }
        return true;
    }

    /** Mirrors {@code validate_live_notification}. */
    public static boolean isValidLive(NotificationContent.Live live) {
        if (live == null) return true;
        if (live.phase != NotificationContent.LIVE_PHASE_ACTIVE
                && live.phase != NotificationContent.LIVE_PHASE_ENDED) {
            return false;
        }
        if (live.compactLabel != null
                && !validateText(live.compactLabel, NvNotificationsPolicy.MAX_NOTIFICATION_LIVE_COMPACT_LABEL_BYTES, false)) {
            return false;
        }
        if (live.stateBytesLength() > NvNotificationsPolicy.MAX_NOTIFICATION_LIVE_STATE_BYTES) {
            return false;
        }
        final NotificationContent.LiveProgress prog = live.progress;
        if (prog != null) {
            if (prog.value != null && (!Float.isFinite(prog.value) || prog.value < 0.0f || prog.value > 1.0f)) {
                return false;
            }
            if (prog.segments.size() > NvNotificationsPolicy.MAX_NOTIFICATION_LIVE_SEGMENTS
                    || prog.milestones.size() > NvNotificationsPolicy.MAX_NOTIFICATION_LIVE_MILESTONES) {
                return false;
            }
            for (NotificationContent.LiveMilestone ms : prog.milestones) {
                if (ms == null || !Float.isFinite(ms.position) || ms.position < 0.0f || ms.position > 1.0f) {
                    return false;
                }
            }
        }
        return true;
    }

    /** Validates a remote push device token / endpoint (bounded, visible, no control characters). */
    public static boolean isValidPushToken(String token) {
        return token != null
                && !token.isEmpty()
                && validateText(token, NvNotificationsPolicy.MAX_NOTIFICATION_PUSH_TOKEN_BYTES, true)
                && !hasDisallowedUriChars(token);
    }

    public static String sanitizeSingleLine(String input) {
        if (input == null || input.isEmpty()) return input;
        return sanitize(input, false);
    }

    public static String sanitizeBody(String input) {
        if (input == null || input.isEmpty()) return input;
        return sanitize(input, true);
    }

    /** Sanitizes single-line text and drops it ({@code null}) when nothing visible remains. */
    static String sanitizeOptionalLine(String input) {
        if (input == null) return null;
        final String clean = sanitizeSingleLine(input);
        return hasVisibleContent(clean) ? clean : null;
    }

    /**
     * Sanitizes user-entered inline reply text: strips disallowed controls (keeping {@code \n} /
     * {@code \t}) and truncates at a code point boundary to {@code MAX_NOTIFICATION_REPLY_BYTES}.
     */
    public static String sanitizeReply(CharSequence raw) {
        if (raw == null) return null;
        return truncateUtf8(sanitizeBody(raw.toString()), NvNotificationsPolicy.MAX_NOTIFICATION_REPLY_BYTES);
    }

    /** Truncates {@code s} at a code point boundary so its UTF-8 encoding fits {@code maxBytes}. */
    static String truncateUtf8(String s, int maxBytes) {
        if (s == null) return null;
        int bytes = 0;
        final int len = s.length();
        for (int i = 0; i < len; ) {
            final int cp = s.codePointAt(i);
            final int step = Character.charCount(cp);
            final int w = cp < 0x80 ? 1 : cp < 0x800 ? 2 : cp < 0x10000 ? 3 : 4;
            if (bytes + w > maxBytes) return s.substring(0, i);
            bytes += w;
            i += step;
        }
        return s;
    }

    private static String sanitize(String input, boolean allowBodyBreaks) {
        final int len = input.length();
        boolean needsClean = false;
        for (int i = 0; i < len; ) {
            final int cp = input.codePointAt(i);
            i += Character.charCount(cp);
            if (shouldStrip(cp, allowBodyBreaks)) {
                needsClean = true;
                break;
            }
        }
        if (!needsClean) return input;
        final StringBuilder sb = new StringBuilder(len);
        for (int i = 0; i < len; ) {
            final int cp = input.codePointAt(i);
            i += Character.charCount(cp);
            if (!shouldStrip(cp, allowBodyBreaks)) {
                sb.appendCodePoint(cp);
            }
        }
        return sb.toString();
    }

    private static boolean shouldStrip(int cp, boolean allowBodyBreaks) {
        if (cp < 0x80) {
            return allowBodyBreaks ? isBodyDisallowedControl(cp) : isAsciiControl(cp);
        }
        return isUnicodeDisallowedControlOrBidi(cp);
    }

    /**
     * Validates every field of {@code raw} against {@code validate_notification_request} and returns
     * the {@code sanitize_notification_request} copy, or {@code null} on any contract violation.
     */
    public static NotificationContent sanitize(NotificationContent raw) {
        if (raw == null || !isValidId(raw.id)) return null;
        if (!validateText(raw.title, NvNotificationsPolicy.MAX_NOTIFICATION_TITLE_BYTES, true)) return null;
        if (!validateText(raw.body, NvNotificationsPolicy.MAX_NOTIFICATION_BODY_BYTES, false)) return null;
        if (!validateText(raw.subtitle, NvNotificationsPolicy.MAX_NOTIFICATION_SUBTITLE_BYTES, false)) return null;
        if (raw.tag != null && !isValidTag(raw.tag)) return null;
        if (raw.channelId != null && !isValidChannelId(raw.channelId)) return null;
        if (raw.url != null && !isValidUrl(raw.url)) return null;
        if (!isValidTrigger(raw.trigger)) return null;
        if (raw.urgency < NativeNotificationsHost.URGENCY_LOW || raw.urgency > NativeNotificationsHost.URGENCY_CRITICAL) {
            return null;
        }
        if (raw.badge != null && raw.badge < 0) return null;
        if (raw.actions.size() > NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS) return null;
        if (raw.attachments.size() > NvNotificationsPolicy.MAX_NOTIFICATION_ATTACHMENTS) return null;
        if (!isValidData(raw.data)) return null;
        if (!isValidLive(raw.live)) return null;

        final List<NotificationContent.Action> actions = new ArrayList<>(raw.actions.size());
        for (NotificationContent.Action a : raw.actions) {
            if (!isValidAction(a)) return null;
            for (NotificationContent.Action prev : actions) {
                if (prev.id.equals(a.id)) return null;
            }
            actions.add(new NotificationContent.Action(
                    a.id,
                    sanitizeSingleLine(a.label),
                    a.kind,
                    a.destructive,
                    a.foreground,
                    sanitizeOptionalLine(a.inputPlaceholder),
                    sanitizeOptionalLine(a.submitLabel)));
        }
        for (NotificationContent.Attachment att : raw.attachments) {
            if (!isValidAttachment(att)) return null;
        }
        final List<NotificationContent.DataEntry> data = new ArrayList<>(raw.data.size());
        for (NotificationContent.DataEntry e : raw.data) {
            data.add(new NotificationContent.DataEntry(e.key, sanitizeBody(e.value)));
        }
        final NotificationContent.Live cleanLive = raw.live != null
                ? raw.live.withCompactLabel(sanitizeOptionalLine(raw.live.compactLabel))
                : null;
        return raw.toBuilder()
                .title(sanitizeSingleLine(raw.title))
                .body(sanitizeBody(raw.body))
                .subtitle(sanitizeOptionalLine(raw.subtitle))
                .actions(actions)
                .data(data)
                .live(cleanLive)
                .build();
    }
}
