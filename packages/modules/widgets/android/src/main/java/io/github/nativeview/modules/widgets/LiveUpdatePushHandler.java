package io.github.nativeview.modules.widgets;

import android.content.Context;
import android.util.Base64;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Locale;
import java.util.Map;

/**
 * Parses {@code nv_live_activity_*} remote push data payloads (e.g. from FCM) and dispatches
 * {@code start} / {@code update} / {@code end} directly to {@link NvLiveUpdateManager}.
 */
public final class LiveUpdatePushHandler {
    public static final String KEY_OP = "nv_live_activity_op";
    public static final String KEY_ACTIVITY_ID = "nv_live_activity_id";
    public static final String KEY_KIND = "nv_live_activity_kind";
    public static final String KEY_INSTANCE_ID = "nv_live_activity_instance_id";
    public static final String KEY_REV = "nv_live_activity_rev";
    public static final String KEY_TITLE = "nv_live_activity_title";
    public static final String KEY_SUBTITLE = "nv_live_activity_subtitle";
    public static final String KEY_SHORT_TEXT = "nv_live_activity_short_text";
    public static final String KEY_PROGRESS = "nv_live_activity_progress";
    public static final String KEY_ACCENT_RGBA = "nv_live_activity_accent_rgba";
    public static final String KEY_SEGMENTS = "nv_live_activity_segments";
    public static final String KEY_POINTS = "nv_live_activity_points";
    public static final String KEY_STYLED_BY_PROGRESS = "nv_live_activity_styled_by_progress";
    public static final String KEY_TRACKER_ICON = "nv_live_activity_tracker_icon";
    public static final String KEY_START_ICON = "nv_live_activity_start_icon";
    public static final String KEY_END_ICON = "nv_live_activity_end_icon";
    public static final String KEY_TIMER_MS = "nv_live_activity_timer_ms";
    public static final String KEY_TIMER_COUNTDOWN = "nv_live_activity_timer_countdown";
    public static final String KEY_URL = "nv_live_activity_url";
    public static final String KEY_STATE_B64 = "nv_live_activity_state_b64";
    public static final String KEY_DISMISSAL = "nv_live_activity_dismissal";
    public static final String KEY_DISMISS_AFTER_S = "nv_live_activity_dismiss_after_s";

    private static final int MAX_PUSH_SEGMENTS = 32;
    private static final int MAX_PUSH_STATE_B64_CHARS = 4_096;
    private static final String SCHEME_RES_DRAWABLE = "res://drawable/";

    private LiveUpdatePushHandler() {}

    /**
     * Handles a remote push data map using the active {@link NvWidgetsHost} manager (or a shared
     * process-wide persistence-backed {@link NvLiveUpdateManager} on cold background wake-up).
     */
    public static boolean handlePushData(Context context, Map<String, String> data) {
        if (context == null || data == null || !data.containsKey(KEY_OP)) {
            return false;
        }
        final NvLiveUpdateManager mgr = NvWidgetsHost.liveUpdateManagerOrCreate(context);
        return handlePushData(mgr, data);
    }

    /** Dispatches a remote push data map against an explicit {@link NvLiveUpdateManager}. */
    public static boolean handlePushData(NvLiveUpdateManager manager, Map<String, String> data) {
        if (manager == null || data == null) {
            return false;
        }
        final String opRaw = LiveUpdateSupport.resolveOptionalText(data.get(KEY_OP));
        if (opRaw == null) {
            return false;
        }
        final String op = opRaw.toLowerCase(Locale.ROOT);
        final Long rev = parseUnsignedLongOrDefault(data.get(KEY_REV), 1L);
        if (rev == null) {
            return true; // Reject negative/malformed revision safely without bricking the activity.
        }
        final byte[] stateBytes = decodeStateB64(data.get(KEY_STATE_B64));
        if (stateBytes == null) {
            return true;
        }
        final WidgetTypes.LiveActivitySummary summary = parseSummary(data);

        try {
            switch (op) {
                case "start": {
                    final String kind = LiveUpdateSupport.resolveOptionalText(data.get(KEY_KIND));
                    if (kind == null) return true;
                    final String instanceId = data.get(KEY_INSTANCE_ID) != null ? data.get(KEY_INSTANCE_ID) : "";
                    manager.startLiveActivity(new WidgetTypes.LiveActivityStartRequest(
                            kind, instanceId, rev, stateBytes, null, 90.0, summary));
                    return true;
                }
                case "update": {
                    final String activityId = LiveUpdateSupport.resolveOptionalText(data.get(KEY_ACTIVITY_ID));
                    if (activityId == null) return true;
                    manager.updateLiveActivity(new WidgetTypes.LiveActivityUpdateRequest(
                            activityId, rev, stateBytes, null, 90.0, summary));
                    return true;
                }
                case "end": {
                    final String activityId = LiveUpdateSupport.resolveOptionalText(data.get(KEY_ACTIVITY_ID));
                    if (activityId == null) return true;
                    final int policy = parseDismissalPolicy(data.get(KEY_DISMISSAL));
                    final Long dismissAfterS = parseOptLong(data.get(KEY_DISMISS_AFTER_S));
                    manager.endLiveActivity(new WidgetTypes.LiveActivityEndRequest(
                            activityId, rev, stateBytes, policy, dismissAfterS, summary));
                    return true;
                }
                default:
                    return false;
            }
        } catch (RuntimeException ignored) {
            return true;
        }
    }

    static WidgetTypes.LiveActivitySummary parseSummary(Map<String, String> data) {
        final String title = LiveUpdateSupport.resolveOptionalText(data.get(KEY_TITLE));
        if (title == null) {
            return null;
        }
        final String subtitle = LiveUpdateSupport.resolveOptionalText(data.get(KEY_SUBTITLE));
        final String shortText = LiveUpdateSupport.resolveOptionalText(data.get(KEY_SHORT_TEXT));
        final Float progress = parseOptFloat(data.get(KEY_PROGRESS));
        final Integer accentRgba = parseHexRgba(data.get(KEY_ACCENT_RGBA));
        final List<WidgetTypes.LiveActivitySegment> segments = parseSegments(data.get(KEY_SEGMENTS));
        final List<LiveUpdateTypes.LiveActivityPoint> points = parsePoints(data.get(KEY_POINTS));
        final Boolean styledByProgress = parseOptBool(data.get(KEY_STYLED_BY_PROGRESS));
        // Remote push icon URIs are strictly confined to validated app drawable names.
        final String trackerIcon = sanitizePushIconUri(data.get(KEY_TRACKER_ICON));
        final String startIcon = sanitizePushIconUri(data.get(KEY_START_ICON));
        final String endIcon = sanitizePushIconUri(data.get(KEY_END_ICON));
        final Long timerMs = parseOptLong(data.get(KEY_TIMER_MS));
        final LiveUpdateTypes.LiveActivityTimer timer = timerMs != null
                ? new LiveUpdateTypes.LiveActivityTimer(timerMs, Boolean.TRUE.equals(parseOptBool(data.get(KEY_TIMER_COUNTDOWN))))
                : null;
        final String url = LiveUpdateSupport.resolveOptionalText(data.get(KEY_URL));
        return new WidgetTypes.LiveActivitySummary(
                title, subtitle, shortText, progress, accentRgba, segments,
                points, styledByProgress, trackerIcon, startIcon, endIcon, timer, url, Collections.emptyList());
    }

    static String sanitizePushIconUri(String raw) {
        final String clean = LiveUpdateSupport.resolveOptionalText(raw);
        if (clean == null || !clean.startsWith(SCHEME_RES_DRAWABLE)) {
            return null;
        }
        final String name = clean.substring(SCHEME_RES_DRAWABLE.length()).trim();
        return LiveUpdateIntents.isValidDrawableName(name) ? (SCHEME_RES_DRAWABLE + name) : null;
    }

    /** Parses {@code "65:#2563EBFF,35:#CBD5E1FF"} (capped at {@value #MAX_PUSH_SEGMENTS}). */
    static List<WidgetTypes.LiveActivitySegment> parseSegments(String raw) {
        final String clean = LiveUpdateSupport.resolveOptionalText(raw);
        if (clean == null) return Collections.emptyList();
        final String[] parts = clean.split(",");
        final List<WidgetTypes.LiveActivitySegment> out = new ArrayList<>(Math.min(parts.length, MAX_PUSH_SEGMENTS));
        for (String part : parts) {
            if (out.size() >= MAX_PUSH_SEGMENTS) break;
            final int colon = part.indexOf(':');
            if (colon <= 0 || colon >= part.length() - 1) continue;
            final Long len = parseOptLong(part.substring(0, colon));
            final Integer rgba = parseHexRgba(part.substring(colon + 1));
            if (len != null && len > 0L && len <= 0xFFFF_FFFFL && rgba != null) {
                out.add(new WidgetTypes.LiveActivitySegment(len.intValue(), rgba));
            }
        }
        return out;
    }

    /** Parses {@code "0.25:#10B981FF,0.75"} (capped at {@link LiveUpdateTypes#MAX_POINTS}). */
    static List<LiveUpdateTypes.LiveActivityPoint> parsePoints(String raw) {
        final String clean = LiveUpdateSupport.resolveOptionalText(raw);
        if (clean == null) return Collections.emptyList();
        final String[] parts = clean.split(",");
        final List<LiveUpdateTypes.LiveActivityPoint> out =
                new ArrayList<>(Math.min(parts.length, LiveUpdateTypes.MAX_POINTS));
        for (String part : parts) {
            if (out.size() >= LiveUpdateTypes.MAX_POINTS) break;
            final String trimmed = part.trim();
            if (trimmed.isEmpty()) continue;
            final int colon = trimmed.indexOf(':');
            final Float pos = parseOptFloat(colon > 0 ? trimmed.substring(0, colon) : trimmed);
            final Integer rgba = colon > 0 ? parseHexRgba(trimmed.substring(colon + 1)) : null;
            if (pos != null && Float.isFinite(pos)) {
                out.add(new LiveUpdateTypes.LiveActivityPoint(pos, rgba));
            }
        }
        return out;
    }

    static Integer parseHexRgba(String raw) {
        final String clean = LiveUpdateSupport.resolveOptionalText(raw);
        if (clean == null) return null;
        String hex = clean;
        if (hex.startsWith("#")) hex = hex.substring(1);
        else if (hex.startsWith("0x") || hex.startsWith("0X")) hex = hex.substring(2);
        if (hex.length() != 8) return null;
        try {
            return (int) Long.parseUnsignedLong(hex, 16);
        } catch (NumberFormatException ignored) {
            return null;
        }
    }

    private static int parseDismissalPolicy(String raw) {
        final String clean = LiveUpdateSupport.resolveOptionalText(raw);
        if (clean == null) return WidgetTypes.LiveActivityDismissalPolicy.DEFAULT;
        switch (clean.toLowerCase(Locale.ROOT)) {
            case "immediate":
                return WidgetTypes.LiveActivityDismissalPolicy.IMMEDIATE;
            case "after_date":
            case "afterdate":
                return WidgetTypes.LiveActivityDismissalPolicy.AFTER_DATE;
            default:
                return WidgetTypes.LiveActivityDismissalPolicy.DEFAULT;
        }
    }

    private static byte[] decodeStateB64(String b64) {
        final String clean = LiveUpdateSupport.resolveOptionalText(b64);
        if (clean == null) return new byte[0];
        if (clean.length() > MAX_PUSH_STATE_B64_CHARS) return null;
        try {
            final byte[] decoded = Base64.decode(clean, Base64.DEFAULT);
            return decoded.length > WidgetTypes.MAX_LIVE_ACTIVITY_STATE_BYTES ? null : decoded;
        } catch (IllegalArgumentException ignored) {
            return null;
        }
    }

    private static Long parseUnsignedLongOrDefault(String raw, long fallback) {
        final String clean = LiveUpdateSupport.resolveOptionalText(raw);
        if (clean == null) return fallback;
        if (clean.startsWith("-") || clean.startsWith("+")) return null;
        try {
            return Long.parseUnsignedLong(clean);
        } catch (NumberFormatException ignored) {
            return null;
        }
    }

    private static Long parseOptLong(String raw) {
        final String clean = LiveUpdateSupport.resolveOptionalText(raw);
        if (clean == null) return null;
        try {
            return Long.parseLong(clean);
        } catch (NumberFormatException ignored) {
            return null;
        }
    }

    private static Float parseOptFloat(String raw) {
        final String clean = LiveUpdateSupport.resolveOptionalText(raw);
        if (clean == null) return null;
        try {
            final float f = Float.parseFloat(clean);
            return Float.isFinite(f) ? f : null;
        } catch (NumberFormatException ignored) {
            return null;
        }
    }

    private static Boolean parseOptBool(String raw) {
        final String clean = LiveUpdateSupport.resolveOptionalText(raw);
        if (clean == null) return null;
        if ("true".equalsIgnoreCase(clean) || "1".equals(clean)) return Boolean.TRUE;
        if ("false".equalsIgnoreCase(clean) || "0".equals(clean)) return Boolean.FALSE;
        return null;
    }
}
