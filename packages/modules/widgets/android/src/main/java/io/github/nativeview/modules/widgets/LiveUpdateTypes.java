package io.github.nativeview.modules.widgets;

import java.util.Objects;

/**
 * Extended Live Activity / Android Live Update value types matching
 * {@code packages/modules/widgets/src/spec.rs}.
 */
public final class LiveUpdateTypes {
    private LiveUpdateTypes() {}

    /** Maximum interactive action buttons rendered on one Live Update notification. */
    public static final int MAX_ACTIONS = 3;

    /** Maximum milestone points rendered on one Live Update progress track. */
    public static final int MAX_POINTS = 16;

    /** One milestone point along a Live Update progress track ({@code ProgressStyle.Point}). */
    public static final class LiveActivityPoint {
        public final float position;
        public final Integer colorRgba;

        public LiveActivityPoint(float position, Integer colorRgba) {
            this.position = position;
            this.colorRgba = colorRgba;
        }

        public Integer toAndroidArgb() {
            return colorRgba != null ? WidgetTypes.packedRgbaToArgb(colorRgba) : null;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof LiveActivityPoint)) return false;
            final LiveActivityPoint other = (LiveActivityPoint) o;
            return Float.compare(position, other.position) == 0
                    && Objects.equals(colorRgba, other.colorRgba);
        }

        @Override
        public int hashCode() {
            return Objects.hash(position, colorRgba);
        }
    }

    /** Live chronometer or countdown timer matching {@code WidgetsHostSpec::LiveActivityTimer}. */
    public static final class LiveActivityTimer {
        public final long targetUnixMs;
        public final boolean countDown;

        public LiveActivityTimer(long targetUnixMs, boolean countDown) {
            this.targetUnixMs = targetUnixMs;
            this.countDown = countDown;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof LiveActivityTimer)) return false;
            final LiveActivityTimer other = (LiveActivityTimer) o;
            return targetUnixMs == other.targetUnixMs && countDown == other.countDown;
        }

        @Override
        public int hashCode() {
            return Objects.hash(targetUnixMs, countDown);
        }
    }

    /** Interactive action button matching {@code WidgetsHostSpec::LiveActivityAction}. */
    public static final class LiveActivityAction {
        public final String id;
        public final String label;
        public final String url;
        public final boolean foreground;

        public LiveActivityAction(String id, String label, String url, boolean foreground) {
            this.id = Objects.requireNonNull(id, "id");
            this.label = Objects.requireNonNull(label, "label");
            this.url = url;
            this.foreground = foreground;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof LiveActivityAction)) return false;
            final LiveActivityAction other = (LiveActivityAction) o;
            return foreground == other.foreground
                    && id.equals(other.id)
                    && label.equals(other.label)
                    && Objects.equals(url, other.url);
        }

        @Override
        public int hashCode() {
            return Objects.hash(id, label, url, foreground);
        }
    }

    /** Host capability and OS promotion status matching {@code WidgetsHostSpec::LiveActivityCapabilities}. */
    public static final class LiveActivityCapabilities {
        public final boolean supported;
        public final boolean enabled;
        public final boolean promotedEnabled;
        public final boolean supportsProgressStyle;
        public final boolean supportsRemotePush;

        public LiveActivityCapabilities(
                boolean supported,
                boolean enabled,
                boolean promotedEnabled,
                boolean supportsProgressStyle,
                boolean supportsRemotePush) {
            this.supported = supported;
            this.enabled = enabled;
            this.promotedEnabled = promotedEnabled;
            this.supportsProgressStyle = supportsProgressStyle;
            this.supportsRemotePush = supportsRemotePush;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof LiveActivityCapabilities)) return false;
            final LiveActivityCapabilities other = (LiveActivityCapabilities) o;
            return supported == other.supported
                    && enabled == other.enabled
                    && promotedEnabled == other.promotedEnabled
                    && supportsProgressStyle == other.supportsProgressStyle
                    && supportsRemotePush == other.supportsRemotePush;
        }

        @Override
        public int hashCode() {
            return Objects.hash(supported, enabled, promotedEnabled, supportsProgressStyle, supportsRemotePush);
        }
    }

    /** Active Live Activity metadata matching {@code WidgetsHostSpec::ActiveLiveActivityInfo}. */
    public static final class ActiveLiveActivityInfo {
        public final String activityId;
        public final String kind;
        public final long rev;
        public final boolean isPromoted;

        public ActiveLiveActivityInfo(String activityId, String kind, long rev, boolean isPromoted) {
            this.activityId = Objects.requireNonNull(activityId, "activityId");
            this.kind = Objects.requireNonNull(kind, "kind");
            this.rev = rev;
            this.isPromoted = isPromoted;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof ActiveLiveActivityInfo)) return false;
            final ActiveLiveActivityInfo other = (ActiveLiveActivityInfo) o;
            return rev == other.rev
                    && isPromoted == other.isPromoted
                    && activityId.equals(other.activityId)
                    && kind.equals(other.kind);
        }

        @Override
        public int hashCode() {
            return Objects.hash(activityId, kind, rev, isPromoted);
        }
    }
}
