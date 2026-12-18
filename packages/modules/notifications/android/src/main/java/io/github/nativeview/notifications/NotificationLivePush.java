package io.github.nativeview.notifications;

import io.github.nativeview.notifications.live.LiveUpdates;
import android.content.Context;
import android.util.Base64;

import io.github.nativeview.notifications.generated.NvNotificationsPolicy;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Locale;
import java.util.Map;

/**
 * Parses {@code nv_live_*} remote push data payloads (e.g. from FCM) and dispatches
 * {@code start} / {@code update} / {@code end} directly through {@link NativeNotificationsHost}.
 */
public final class NotificationLivePush {
    public static final String KEY_OP = "nv_live_op";
    public static final String KEY_ID = "nv_live_id";
    public static final String KEY_REV = "nv_live_rev";
    public static final String KEY_TITLE = "nv_live_title";
    public static final String KEY_BODY = "nv_live_body";
    public static final String KEY_SUBTITLE = "nv_live_subtitle";
    public static final String KEY_COMPACT_LABEL = "nv_live_compact_label";
    public static final String KEY_PROGRESS = "nv_live_progress";
    public static final String KEY_ACCENT_RGBA = "nv_live_accent_rgba";
    public static final String KEY_SEGMENTS = "nv_live_segments";
    public static final String KEY_MILESTONES = "nv_live_milestones";
    public static final String KEY_FILL_BY_PROGRESS = "nv_live_fill_by_progress";
    public static final String KEY_TRACKER_ICON = "nv_live_tracker_icon";
    public static final String KEY_START_ICON = "nv_live_start_icon";
    public static final String KEY_END_ICON = "nv_live_end_icon";
    public static final String KEY_TIMER_MS = "nv_live_timer_ms";
    public static final String KEY_TIMER_COUNTDOWN = "nv_live_timer_countdown";
    public static final String KEY_STALE_AFTER_S = "nv_live_stale_after_s";
    public static final String KEY_DISMISS_AFTER_S = "nv_live_dismiss_after_s";
    public static final String KEY_KIND = "nv_live_kind";
    public static final String KEY_STATE_B64 = "nv_live_state_b64";
    public static final String KEY_URL = "nv_live_url";

    private static final int MAX_PUSH_STATE_B64_CHARS = 4_096;

    private NotificationLivePush() {}

    /** {@code true} when {@code data} carries live-notification push keys ({@code nv_live_op} or {@code nv_live_rev}). */
    public static boolean isLivePush(Map<String, String> data) {
        return data != null && (data.containsKey(KEY_OP) || data.containsKey(KEY_REV));
    }

    /**
     * Parses a remote push data map and posts directly through {@link NativeNotificationsHost}.
     * Returns {@code true} when the payload was recognized as a live notification push (including
     * safely rejected malformed live payloads).
     */
    public static boolean handle(
            Context context,
            String fallbackId,
            String fallbackTitle,
            String fallbackBody,
            String fallbackUrl,
            Map<String, String> data) {
        if (context == null || !isLivePush(data)) return false;

        final String opRaw = LiveUpdates.trimToNull(data.get(KEY_OP));
        final String op = opRaw != null ? opRaw.toLowerCase(Locale.ROOT) : "update";
        final int phase;
        switch (op) {
            case "start":
            case "update":
                phase = NotificationContent.LIVE_PHASE_ACTIVE;
                break;
            case "end":
                phase = NotificationContent.LIVE_PHASE_ENDED;
                break;
            default:
                return false;
        }

        final long defaultRev = phase == NotificationContent.LIVE_PHASE_ENDED ? Long.MAX_VALUE : 1L;
        final Long rev = LiveUpdates.parseUnsignedLongOrDefault(data.get(KEY_REV), defaultRev);
        if (rev == null) {
            return true; // Reject negative/malformed revision safely.
        }

        final String targetId = resolveId(data, fallbackId);
        if (!NotificationValidator.isValidId(targetId)) {
            return true;
        }

        final byte[] stateBytes = decodeStateB64(data.get(KEY_STATE_B64));
        if (stateBytes == null) {
            return true;
        }

        final Long staleAfterS = LiveUpdates.parseOptLong(data.get(KEY_STALE_AFTER_S));
        final Long dismissAfterS = LiveUpdates.parseOptLong(data.get(KEY_DISMISS_AFTER_S));
        final String kind = LiveUpdates.trimToNull(data.get(KEY_KIND));
        final String compactLabel = LiveUpdates.trimToNull(data.get(KEY_COMPACT_LABEL));
        final NotificationContent.LiveProgress progress = parseProgress(data);
        final NotificationContent.LiveTimer timer = parseTimer(data);

        String title = LiveUpdates.trimToNull(data.get(KEY_TITLE));
        if (title == null) title = LiveUpdates.trimToNull(fallbackTitle);
        if (title == null) {
            if (phase == NotificationContent.LIVE_PHASE_ENDED
                    && dismissAfterS != null
                    && LiveUpdates.saturatingDelayMs(dismissAfterS, NotificationLivePlatform.nowMs()) <= 0L) {
                title = targetId;
            } else {
                return true;
            }
        }

        String body = LiveUpdates.trimToNull(data.get(KEY_BODY));
        if (body == null) body = LiveUpdates.trimToNull(fallbackBody);
        final String subtitle = LiveUpdates.trimToNull(data.get(KEY_SUBTITLE));

        String url = LiveUpdates.trimToNull(data.get(KEY_URL));
        if (url == null) url = LiveUpdates.trimToNull(fallbackUrl);
        if (url != null && !NotificationValidator.isValidUrl(url)) {
            url = null;
        }

        final NotificationContent.Live live = new NotificationContent.Live(
                phase, rev, compactLabel, progress, timer, staleAfterS, dismissAfterS, kind, stateBytes);

        final NotificationContent content = NotificationContent.builder(targetId, title)
                .body(body != null ? body : "")
                .subtitle(subtitle)
                .url(url)
                .remote(true)
                .live(live)
                .build();

        new NativeNotificationsHost(context).scheduleOrShow(content);
        return true;
    }

    private static String resolveId(Map<String, String> data, String fallbackId) {
        final String liveId = LiveUpdates.trimToNull(data.get(KEY_ID));
        if (liveId != null) return liveId;
        final String nvId = LiveUpdates.trimToNull(data.get("nv_id"));
        if (nvId != null) return nvId;
        return LiveUpdates.trimToNull(fallbackId);
    }

    private static NotificationContent.LiveProgress parseProgress(Map<String, String> data) {
        final Float value = parseOptUnitFloat(data.get(KEY_PROGRESS));
        final Integer accentRgba = LiveUpdates.parseHexRgba(data.get(KEY_ACCENT_RGBA));
        final List<NotificationContent.LiveSegment> segments = parseSegments(data.get(KEY_SEGMENTS));
        final List<NotificationContent.LiveMilestone> milestones = parseMilestones(data.get(KEY_MILESTONES));
        final Boolean fillByProgress = LiveUpdates.parseOptBool(data.get(KEY_FILL_BY_PROGRESS));
        // Remote push icon URIs are strictly confined to validated app drawable names.
        final String tracker = sanitizePushIconUri(data.get(KEY_TRACKER_ICON));
        final String start = sanitizePushIconUri(data.get(KEY_START_ICON));
        final String end = sanitizePushIconUri(data.get(KEY_END_ICON));
        final NotificationContent.LiveIcons icons = (tracker != null || start != null || end != null)
                ? new NotificationContent.LiveIcons(tracker, start, end)
                : null;
        if (value == null && accentRgba == null && segments.isEmpty()
                && milestones.isEmpty() && fillByProgress == null && icons == null) {
            return null;
        }
        return new NotificationContent.LiveProgress(value, accentRgba, segments, milestones, fillByProgress, icons);
    }

    private static NotificationContent.LiveTimer parseTimer(Map<String, String> data) {
        final Long timerMs = LiveUpdates.parseOptLong(data.get(KEY_TIMER_MS));
        if (timerMs == null) return null;
        final boolean countDown = Boolean.TRUE.equals(LiveUpdates.parseOptBool(data.get(KEY_TIMER_COUNTDOWN)));
        return new NotificationContent.LiveTimer(timerMs, countDown);
    }

    static String sanitizePushIconUri(String raw) {
        final String clean = LiveUpdates.trimToNull(raw);
        if (clean == null || !clean.startsWith(LiveUpdates.SCHEME_RES_DRAWABLE)) return null;
        final String name = clean.substring(LiveUpdates.SCHEME_RES_DRAWABLE.length()).trim();
        return LiveUpdates.isValidDrawableName(name) ? (LiveUpdates.SCHEME_RES_DRAWABLE + name) : null;
    }

    /** Parses {@code "65:#2563EBFF,35:#CBD5E1FF"} capped at {@code MAX_NOTIFICATION_LIVE_SEGMENTS}. */
    static List<NotificationContent.LiveSegment> parseSegments(String raw) {
        final String clean = LiveUpdates.trimToNull(raw);
        if (clean == null) return Collections.emptyList();
        final String[] parts = clean.split(",");
        final int cap = NvNotificationsPolicy.MAX_NOTIFICATION_LIVE_SEGMENTS;
        final List<NotificationContent.LiveSegment> out = new ArrayList<>(Math.min(parts.length, cap));
        for (String part : parts) {
            if (out.size() >= cap) break;
            final int colon = part.indexOf(':');
            if (colon <= 0 || colon >= part.length() - 1) continue;
            final Long len = LiveUpdates.parseOptLong(part.substring(0, colon));
            final Integer rgba = LiveUpdates.parseHexRgba(part.substring(colon + 1));
            if (len != null && len > 0L && len <= 0xFFFF_FFFFL && rgba != null) {
                out.add(new NotificationContent.LiveSegment(len.intValue(), rgba));
            }
        }
        return out;
    }

    /** Parses {@code "0.25:#10B981FF,0.75"} capped at {@code MAX_NOTIFICATION_LIVE_MILESTONES}. */
    static List<NotificationContent.LiveMilestone> parseMilestones(String raw) {
        final String clean = LiveUpdates.trimToNull(raw);
        if (clean == null) return Collections.emptyList();
        final String[] parts = clean.split(",");
        final int cap = NvNotificationsPolicy.MAX_NOTIFICATION_LIVE_MILESTONES;
        final List<NotificationContent.LiveMilestone> out = new ArrayList<>(Math.min(parts.length, cap));
        for (String part : parts) {
            if (out.size() >= cap) break;
            final String trimmed = part.trim();
            if (trimmed.isEmpty()) continue;
            final int colon = trimmed.indexOf(':');
            final Float pos = parseOptUnitFloat(colon > 0 ? trimmed.substring(0, colon) : trimmed);
            final Integer rgba = colon > 0 ? LiveUpdates.parseHexRgba(trimmed.substring(colon + 1)) : null;
            if (pos != null) {
                out.add(new NotificationContent.LiveMilestone(pos, rgba));
            }
        }
        return out;
    }

    private static byte[] decodeStateB64(String b64) {
        final String clean = LiveUpdates.trimToNull(b64);
        if (clean == null) return new byte[0];
        if (clean.length() > MAX_PUSH_STATE_B64_CHARS) return null;
        try {
            final byte[] decoded = Base64.decode(clean, Base64.DEFAULT);
            return decoded.length > NvNotificationsPolicy.MAX_NOTIFICATION_LIVE_STATE_BYTES ? null : decoded;
        } catch (IllegalArgumentException ignored) {
            return null;
        }
    }

    private static Float parseOptUnitFloat(String raw) {
        final String clean = LiveUpdates.trimToNull(raw);
        if (clean == null) return null;
        try {
            final float f = Float.parseFloat(clean);
            return (Float.isFinite(f) && f >= 0.0f && f <= 1.0f) ? f : null;
        } catch (NumberFormatException ignored) {
            return null;
        }
    }
}
