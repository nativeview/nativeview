package io.github.nativeview.modules.widgets;

import android.content.Context;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import io.github.nativeview.host.WireCodec;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/** Pure formatting, validation, segment-scaling, and icon resolution helpers for {@link NvLiveUpdateManager}. */
final class LiveUpdateSupport {
    private static final int MAX_SCALED_SEGMENT_TOTAL = 1_000_000;

    private LiveUpdateSupport() {}

    static List<NvLiveUpdateManager.ResolvedSegment> resolveSegmentsForProgressStyle(
            WidgetTypes.LiveActivitySummary summary) {
        if (summary == null || summary.segments.isEmpty()) {
            if (summary != null && summary.progress != null && Float.isFinite(summary.progress)) {
                final Integer accentArgb = summary.accentRgba != null
                        ? WidgetTypes.packedRgbaToArgb(summary.accentRgba)
                        : null;
                return Collections.singletonList(
                        new NvLiveUpdateManager.ResolvedSegment(NvLiveUpdateManager.PROGRESS_MAX_DEFAULT, accentArgb));
            }
            return Collections.emptyList();
        }

        final List<Long> positiveLengths = new ArrayList<>(summary.segments.size());
        final List<Integer> argbColors = new ArrayList<>(summary.segments.size());
        long totalRaw = 0L;
        for (WidgetTypes.LiveActivitySegment seg : summary.segments) {
            final long unsignedLen = Integer.toUnsignedLong(seg.length);
            if (unsignedLen <= 0L) {
                continue;
            }
            positiveLengths.add(unsignedLen);
            argbColors.add(seg.toAndroidArgb());
            totalRaw = (Long.MAX_VALUE - totalRaw < unsignedLen) ? Long.MAX_VALUE : (totalRaw + unsignedLen);
        }
        if (positiveLengths.isEmpty()) {
            if (summary.progress != null && Float.isFinite(summary.progress)) {
                final Integer accentArgb = summary.accentRgba != null
                        ? WidgetTypes.packedRgbaToArgb(summary.accentRgba)
                        : null;
                return Collections.singletonList(
                        new NvLiveUpdateManager.ResolvedSegment(NvLiveUpdateManager.PROGRESS_MAX_DEFAULT, accentArgb));
            }
            return Collections.emptyList();
        }

        final List<NvLiveUpdateManager.ResolvedSegment> out = new ArrayList<>(positiveLengths.size());
        if (totalRaw <= MAX_SCALED_SEGMENT_TOTAL) {
            for (int i = 0; i < positiveLengths.size(); i++) {
                out.add(new NvLiveUpdateManager.ResolvedSegment(positiveLengths.get(i).intValue(), argbColors.get(i)));
            }
        } else {
            final double scale = (double) MAX_SCALED_SEGMENT_TOTAL / (double) totalRaw;
            for (int i = 0; i < positiveLengths.size(); i++) {
                final int scaled = Math.max(1, (int) Math.round(positiveLengths.get(i) * scale));
                out.add(new NvLiveUpdateManager.ResolvedSegment(scaled, argbColors.get(i)));
            }
        }
        return out;
    }

    static List<NvLiveUpdateManager.ResolvedPoint> resolvePointsForProgressStyle(
            WidgetTypes.LiveActivitySummary summary, int progressMax) {
        if (summary == null || summary.points.isEmpty() || progressMax <= 0) {
            return Collections.emptyList();
        }
        final int limit = Math.min(summary.points.size(), LiveUpdateTypes.MAX_POINTS);
        final List<NvLiveUpdateManager.ResolvedPoint> out = new ArrayList<>(limit);
        for (int i = 0; i < limit; i++) {
            final LiveUpdateTypes.LiveActivityPoint pt = summary.points.get(i);
            if (!Float.isFinite(pt.position)) {
                continue;
            }
            final int pos = Math.round(clamp01(pt.position) * progressMax);
            out.add(new NvLiveUpdateManager.ResolvedPoint(pos, pt.toAndroidArgb()));
        }
        return out;
    }

    static List<LiveUpdateTypes.LiveActivityAction> resolveActions(WidgetTypes.LiveActivitySummary summary) {
        if (summary == null || summary.actions.isEmpty()) {
            return Collections.emptyList();
        }
        final List<LiveUpdateTypes.LiveActivityAction> out =
                new ArrayList<>(Math.min(summary.actions.size(), LiveUpdateTypes.MAX_ACTIONS));
        for (LiveUpdateTypes.LiveActivityAction action : summary.actions) {
            if (out.size() >= LiveUpdateTypes.MAX_ACTIONS) {
                break;
            }
            final String id = resolveOptionalText(action.id);
            final String label = resolveOptionalText(action.label);
            if (id == null || label == null) {
                continue;
            }
            out.add(new LiveUpdateTypes.LiveActivityAction(id, label, resolveOptionalText(action.url), action.foreground));
        }
        return out;
    }

    static void validateStateBytes(byte[] bytes, String fieldName) {
        if (bytes != null && bytes.length > WidgetTypes.MAX_LIVE_ACTIVITY_STATE_BYTES) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    fieldName + " exceeds " + WidgetTypes.MAX_LIVE_ACTIVITY_STATE_BYTES + " bytes: " + bytes.length);
        }
    }

    static String resolveTitle(WidgetTypes.LiveActivitySummary summary, String fallbackKind) {
        if (summary != null && summary.title != null && !summary.title.trim().isEmpty()) {
            return summary.title;
        }
        return fallbackKind;
    }

    static String resolveOptionalText(String value) {
        if (value == null) return null;
        final String trimmed = value.trim();
        return trimmed.isEmpty() ? null : trimmed;
    }

    static float clamp01(float value) {
        if (value < 0f) return 0f;
        if (value > 1f) return 1f;
        return value;
    }

    static long saturatingDelayMs(long targetEpochS, long nowMs) {
        if (targetEpochS <= Long.MIN_VALUE / 1000L) {
            return 0L;
        }
        final long targetMs = targetEpochS >= Long.MAX_VALUE / 1000L
                ? Long.MAX_VALUE
                : targetEpochS * 1000L;
        if (targetMs <= nowMs) {
            return 0L;
        }
        final long diff = targetMs - nowMs;
        return diff < 0L ? Long.MAX_VALUE : diff;
    }

    /**
     * Resolves small icon precedence:
     * <ol>
     *   <li>Explicit {@code smallIconOverrideResId} if non-zero.
     *   <li>Manifest {@code <meta-data android:name="io.github.nativeview.widgets.LIVE_UPDATE_SMALL_ICON"
     *       android:resource="@drawable/..." />} if non-zero.
     *   <li>{@code applicationInfo.icon} if non-zero.
     *   <li>{@link android.R.drawable#ic_dialog_info}.
     * </ol>
     */
    static int resolveSmallIcon(Context appContext, int smallIconOverrideResId, String metaDataKey) {
        if (smallIconOverrideResId != 0) {
            return smallIconOverrideResId;
        }
        final ApplicationInfo directInfo = appContext.getApplicationInfo();
        if (directInfo != null && directInfo.metaData != null) {
            final int directMeta = directInfo.metaData.getInt(metaDataKey, 0);
            if (directMeta != 0) {
                return directMeta;
            }
        }
        final PackageManager pm = appContext.getPackageManager();
        if (pm != null) {
            try {
                @SuppressWarnings("deprecation")
                final ApplicationInfo pkgInfo = pm.getApplicationInfo(
                        appContext.getPackageName(), PackageManager.GET_META_DATA);
                if (pkgInfo != null && pkgInfo.metaData != null) {
                    final int pkgMeta = pkgInfo.metaData.getInt(metaDataKey, 0);
                    if (pkgMeta != 0) {
                        return pkgMeta;
                    }
                }
            } catch (PackageManager.NameNotFoundException | RuntimeException ignored) {
                // Fall back to applicationInfo.icon / framework icon.
            }
        }
        final int appIcon = directInfo != null ? directInfo.icon : 0;
        return appIcon != 0 ? appIcon : android.R.drawable.ic_dialog_info;
    }
}
