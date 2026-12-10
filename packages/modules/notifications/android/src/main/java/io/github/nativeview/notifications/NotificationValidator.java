package io.github.nativeview.notifications;

import io.github.nativeview.notifications.generated.NvNotificationsPolicy;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/**
 * Single-source validation and control-character sanitization matching
 * {@code nativeview_notifications::contract} and generated {@link NvNotificationsPolicy} caps.
 *
 * Shared by {@link NativeNotificationsHost}, {@code AndroidNotificationsHost}, and
 * {@code NotificationsFlutterPlugin}.
 */
public final class NotificationValidator {
    private NotificationValidator() {}

    /** {@code NotificationActionKind.Button} raw value. */
    public static final int ACTION_KIND_BUTTON = 0;
    /** {@code NotificationActionKind.TextInput} raw value. */
    public static final int ACTION_KIND_TEXT_INPUT = 1;

    /** One interactive notification action mirroring {@code NotificationAction}. */
    public static final class Action {
        public final String id;
        public final String label;
        public final int kind;
        public final boolean destructive;
        public final boolean foreground;
        public final String inputPlaceholder;
        public final String submitLabel;

        public Action(
                String id,
                String label,
                int kind,
                boolean destructive,
                boolean foreground,
                String inputPlaceholder,
                String submitLabel) {
            this.id = id;
            this.label = label;
            this.kind = kind;
            this.destructive = destructive;
            this.foreground = foreground;
            this.inputPlaceholder = inputPlaceholder;
            this.submitLabel = submitLabel;
        }

        /** Plain tap button. */
        public static Action button(String id, String label) {
            return new Action(id, label, ACTION_KIND_BUTTON, false, false, null, null);
        }

        Action withLabel(String cleanLabel) {
            return new Action(id, cleanLabel, kind, destructive, foreground, inputPlaceholder, submitLabel);
        }
    }

    /** Validated and sanitized notification payload ready for {@link NativeNotificationsHost}. */
    public static final class SanitizedRequest {
        public final String id;
        public final String title;
        public final String body;
        public final String subtitle;
        public final String tag;
        public final List<Action> actions;

        SanitizedRequest(
                String id,
                String title,
                String body,
                String subtitle,
                String tag,
                List<Action> actions) {
            this.id = id;
            this.title = title;
            this.body = body;
            this.subtitle = subtitle;
            this.tag = tag;
            this.actions = actions;
        }
    }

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

    /**
     * Returns UTF-8 byte length without allocating, or {@code -1} if {@code s} contains an
     * unpaired UTF-16 surrogate.
     */
    public static int utf8ByteLengthStrict(String s) {
        int bytes = 0;
        final int len = s.length();
        for (int i = 0; i < len; ) {
            final int cp = s.codePointAt(i);
            final int step = Character.charCount(cp);
            if (cp >= 0xD800 && cp <= 0xDFFF) {
                return -1;
            }
            if (cp < 0x80) {
                bytes += 1;
            } else if (cp < 0x800) {
                bytes += 2;
            } else if (cp < 0x10000) {
                bytes += 3;
            } else {
                bytes += 4;
            }
            i += step;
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
            if (isUnicodeControl(cp)
                    || isUnicodeWhitespace(cp)
                    || isUnicodeDisallowedControlOrBidi(cp)
                    || isZeroWidthOrInvisible(cp)) {
                return false;
            }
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

    /**
     * Validates one action against {@code validate_notification_action}: identifier rules for
     * {@code id}, visible bounded {@code label}, bounded optional input texts, and no input texts on
     * plain buttons.
     */
    public static boolean isValidAction(Action action) {
        if (action == null || !isValidActionId(action.id)) return false;
        if (action.kind != ACTION_KIND_BUTTON && action.kind != ACTION_KIND_TEXT_INPUT) return false;
        if (!validateText(action.label, NvNotificationsPolicy.MAX_NOTIFICATION_ACTION_LABEL_BYTES, true)) {
            return false;
        }
        if (!validateText(action.inputPlaceholder, NvNotificationsPolicy.MAX_NOTIFICATION_ACTION_LABEL_BYTES, false)) {
            return false;
        }
        if (!validateText(action.submitLabel, NvNotificationsPolicy.MAX_NOTIFICATION_ACTION_LABEL_BYTES, false)) {
            return false;
        }
        return action.kind != ACTION_KIND_BUTTON
                || (action.inputPlaceholder == null && action.submitLabel == null);
    }

    public static boolean hasVisibleContent(String value) {
        if (value == null || value.isEmpty()) return false;
        final int len = value.length();
        for (int i = 0; i < len; ) {
            final int cp = value.codePointAt(i);
            i += Character.charCount(cp);
            if (cp >= 0xD800 && cp <= 0xDFFF) return false;
            if (cp == 0) return false;
            if (!isUnicodeControl(cp)
                    && !isUnicodeWhitespace(cp)
                    && !isUnicodeDisallowedControlOrBidi(cp)
                    && !isZeroWidthOrInvisible(cp)) {
                return true;
            }
        }
        return false;
    }

    private static boolean validateText(String value, int maxBytes, boolean requireVisible) {
        if (value == null) return !requireVisible;
        final int utf8Len = utf8ByteLengthStrict(value);
        if (utf8Len < 0 || utf8Len > maxBytes) return false;
        if (value.isEmpty()) return !requireVisible;
        boolean visible = false;
        final int len = value.length();
        for (int i = 0; i < len; ) {
            final int cp = value.codePointAt(i);
            i += Character.charCount(cp);
            if (cp == 0) return false;
            if (!visible
                    && !isUnicodeControl(cp)
                    && !isUnicodeWhitespace(cp)
                    && !isUnicodeDisallowedControlOrBidi(cp)
                    && !isZeroWidthOrInvisible(cp)) {
                visible = true;
            }
        }
        return !requireVisible || visible;
    }

    public static String sanitizeSingleLine(String input) {
        if (input == null || input.isEmpty()) return input;
        return sanitize(input, false);
    }

    public static String sanitizeBody(String input) {
        if (input == null || input.isEmpty()) return input;
        return sanitize(input, true);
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
     * Validates and sanitizes all fields of a notification request against
     * {@link NvNotificationsPolicy}. Returns {@code null} on any contract violation.
     */
    public static SanitizedRequest validateAndSanitize(
            String id,
            String title,
            String body,
            String subtitle,
            String tag,
            List<Action> actions) {
        if (!isValidId(id)) return null;
        if (!validateText(title, NvNotificationsPolicy.MAX_NOTIFICATION_TITLE_BYTES, true)) return null;

        final String rawBody = body != null ? body : "";
        if (!validateText(rawBody, NvNotificationsPolicy.MAX_NOTIFICATION_BODY_BYTES, false)) return null;

        String cleanSubtitle = null;
        if (subtitle != null) {
            if (!validateText(subtitle, NvNotificationsPolicy.MAX_NOTIFICATION_SUBTITLE_BYTES, false)) {
                return null;
            }
            final String sanitized = sanitizeSingleLine(subtitle);
            if (hasVisibleContent(sanitized)) {
                cleanSubtitle = sanitized;
            }
        }

        if (tag != null && !isValidTag(tag)) return null;

        final List<Action> cleanActions;
        if (actions == null || actions.isEmpty()) {
            cleanActions = Collections.emptyList();
        } else {
            if (actions.size() > NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS) {
                return null;
            }
            cleanActions = new ArrayList<>(actions.size());
            for (Action action : actions) {
                if (!isValidAction(action)) return null;
                for (Action prev : cleanActions) {
                    if (prev.id.equals(action.id)) return null;
                }
                cleanActions.add(action.withLabel(sanitizeSingleLine(action.label)));
            }
        }

        return new SanitizedRequest(
                id,
                sanitizeSingleLine(title),
                sanitizeBody(rawBody),
                cleanSubtitle,
                tag,
                cleanActions);
    }
}
