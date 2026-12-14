package io.github.nativeview.modules.widgets;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Objects;

/**
 * Pure-JVM value types, wire constants, and cross-platform budgets for {@code packages/modules/widgets}.
 */
public final class WidgetTypes {
    private WidgetTypes() {}

    /** Maximum widget nesting depth enforced by {@code WidgetScenePublisher} and Android lowering. */
    public static final int MAX_WIDGET_DEPTH = 8;

    /** Maximum live widget nodes after pruning {@code nv.toggle} fallback descendants. */
    public static final int MAX_WIDGET_NODES = 64;

    /** Maximum serialized byte length of a canonical {@code WidgetActionPayload} resource. */
    public static final int MAX_ACTION_PAYLOAD_BYTES = 4_096;

    /** Maximum byte length of {@code LiveActivityStartRequest.state_bytes} / {@code final_state_bytes}. */
    public static final int MAX_LIVE_ACTIVITY_STATE_BYTES = 2_400;

    /** Maximum widget animation duration in milliseconds matching {@code nativeview_widgets::MAX_WIDGET_ANIM_DURATION_MS}. */
    public static final int MAX_WIDGET_ANIM_DURATION_MS = 2_000;

    /** Converts a spec-packed {@code 0xRRGGBBAA} color into Android {@code 0xAARRGGBB}. */
    public static int packedRgbaToArgb(int rgba) {
        return ((rgba & 0xFF) << 24) | ((rgba >>> 8) & 0x00FF_FFFF);
    }

    /** {@code WidgetStyle::style_flags} bits matching {@code nativeview_widgets::tables}. */
    public static final int WIDGET_STYLE_ACCENTABLE = 1 << 0;
    public static final int WIDGET_STYLE_PRIVACY_SENSITIVE = 1 << 1;
    public static final int WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE = 1 << 2;
    public static final int WIDGET_STYLE_MONOSPACED_DIGIT = 1 << 3;

    /** {@code WidgetAction::action_flags} bits matching {@code nativeview_widgets::tables}. */
    public static final int WIDGET_ACTION_TAKES_TOGGLE_BOOL = 1 << 0;
    public static final int WIDGET_ACTION_OPENS_APP = 1 << 1;

    /** {@code WidgetAction::codec} discriminants matching {@code nativeview_widgets::tables}. */
    public static final int WIDGET_ACTION_CODEC_NV_CODEC = 0;
    public static final int WIDGET_ACTION_CODEC_RPC_CBOR = 1;

    /** Cross-platform widget family discriminants matching {@code nativeview_widgets::WidgetFamily}. */
    public static final class WidgetFamily {
        private WidgetFamily() {}

        public static final int SYSTEM_SMALL = 0;
        public static final int SYSTEM_MEDIUM = 1;
        public static final int SYSTEM_LARGE = 2;
        public static final int SYSTEM_EXTRA_LARGE = 3;
        public static final int ACCESSORY_CIRCULAR = 4;
        public static final int ACCESSORY_RECTANGULAR = 5;
        public static final int ACCESSORY_INLINE = 6;
        public static final int LIVE_ACTIVITY_LOCK_SCREEN = 7;
        public static final int LIVE_ACTIVITY_DYNAMIC_ISLAND_COMPACT_LEADING = 8;
        public static final int LIVE_ACTIVITY_DYNAMIC_ISLAND_COMPACT_TRAILING = 9;
        public static final int LIVE_ACTIVITY_DYNAMIC_ISLAND_MINIMAL = 10;
        public static final int LIVE_ACTIVITY_DYNAMIC_ISLAND_EXPANDED_LEADING = 11;
        public static final int LIVE_ACTIVITY_DYNAMIC_ISLAND_EXPANDED_TRAILING = 12;
        public static final int LIVE_ACTIVITY_DYNAMIC_ISLAND_EXPANDED_CENTER = 13;
        public static final int LIVE_ACTIVITY_DYNAMIC_ISLAND_EXPANDED_BOTTOM = 14;

        /** Maps an Android widget cell dimension in dp onto the closest {@code WidgetFamily}. */
        public static int fromSizeDp(float widthDp, float heightDp) {
            if (!Float.isFinite(widthDp) || !Float.isFinite(heightDp)) {
                return SYSTEM_MEDIUM;
            }
            if (widthDp >= 300f && heightDp >= 260f) {
                return SYSTEM_EXTRA_LARGE;
            }
            if (heightDp >= 220f) {
                return SYSTEM_LARGE;
            }
            if (widthDp >= 200f) {
                return SYSTEM_MEDIUM;
            }
            return SYSTEM_SMALL;
        }
    }

    /** Callback returning raw bytes for a published {@code ResourceId} inside a live render batch. */
    @FunctionalInterface
    public interface WidgetResourceLookup {
        byte[] fetch(int resourceId);
    }

    /** Monotonic 16-byte HLC operation identifier matching {@code nativeview_widgets::OpId}. */
    public static final class OpId {
        public static final OpId ZERO = new OpId(0L, 0, 0);

        public final long hlcNs;
        public final int logicalSeq;
        public final int writerNonce;

        public OpId(long hlcNs, int logicalSeq, int writerNonce) {
            this.hlcNs = hlcNs;
            this.logicalSeq = logicalSeq;
            this.writerNonce = writerNonce;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof OpId)) return false;
            final OpId other = (OpId) o;
            return hlcNs == other.hlcNs && logicalSeq == other.logicalSeq && writerNonce == other.writerNonce;
        }

        @Override
        public int hashCode() {
            return Objects.hash(hlcNs, logicalSeq, writerNonce);
        }
    }

    /** One scheduled timeline entry matching {@code nativeview_widgets::WidgetTimelineEntry}. */
    public static final class WidgetTimelineEntry {
        public final long effectiveEpochS;
        public final float relevanceScore;
        private final byte[] stateBytes;

        public WidgetTimelineEntry(long effectiveEpochS, float relevanceScore, byte[] stateBytes) {
            this.effectiveEpochS = effectiveEpochS;
            this.relevanceScore = relevanceScore;
            this.stateBytes = stateBytes == null ? new byte[0] : stateBytes.clone();
        }

        public byte[] stateBytes() {
            return stateBytes.clone();
        }
    }

    /** Schedule policy matching {@code nativeview_widgets::WidgetReloadPolicy}. */
    public static final class WidgetReloadPolicy {
        public enum Kind {
            AT_END,
            AFTER_EPOCH_S,
            NEVER
        }

        public final Kind kind;
        public final long afterEpochS;

        private WidgetReloadPolicy(Kind kind, long afterEpochS) {
            this.kind = kind;
            this.afterEpochS = afterEpochS;
        }

        public static WidgetReloadPolicy atEnd() {
            return new WidgetReloadPolicy(Kind.AT_END, 0L);
        }

        public static WidgetReloadPolicy afterEpochS(long epochS) {
            return new WidgetReloadPolicy(Kind.AFTER_EPOCH_S, epochS);
        }

        public static WidgetReloadPolicy never() {
            return new WidgetReloadPolicy(Kind.NEVER, 0L);
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof WidgetReloadPolicy)) return false;
            final WidgetReloadPolicy other = (WidgetReloadPolicy) o;
            return kind == other.kind && afterEpochS == other.afterEpochS;
        }

        @Override
        public int hashCode() {
            return Objects.hash(kind, afterEpochS);
        }
    }

    /** Timeline metadata matching {@code nativeview_widgets::WidgetTimelineMeta}. */
    public static final class WidgetTimelineMeta {
        public final List<WidgetTimelineEntry> entries;
        public final WidgetReloadPolicy reloadPolicy;

        public WidgetTimelineMeta(List<WidgetTimelineEntry> entries, WidgetReloadPolicy reloadPolicy) {
            this.entries = entries == null
                    ? Collections.emptyList()
                    : Collections.unmodifiableList(new ArrayList<>(entries));
            this.reloadPolicy = reloadPolicy == null ? WidgetReloadPolicy.atEnd() : reloadPolicy;
        }
    }

    /** Selectable v1 configuration option matching {@code nativeview_widgets::WidgetConfigOption}. */
    public static final class WidgetConfigOption {
        public final String id;
        public final String title;
        public final String subtitle;

        public WidgetConfigOption(String id, String title, String subtitle) {
            this.id = Objects.requireNonNull(id, "id");
            this.title = Objects.requireNonNull(title, "title");
            this.subtitle = subtitle;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof WidgetConfigOption)) return false;
            final WidgetConfigOption other = (WidgetConfigOption) o;
            return id.equals(other.id) && title.equals(other.title) && Objects.equals(subtitle, other.subtitle);
        }

        @Override
        public int hashCode() {
            return Objects.hash(id, title, subtitle);
        }
    }

    /** Action dispatch request matching {@code nativeview_widgets::WidgetActionRequest}. */
    public static final class WidgetActionRequest {
        public final long actionId;
        public final long schemaHash;
        private final byte[] payload;
        public final Boolean toggleValue;
        public final long nowNs;

        public WidgetActionRequest(
                long actionId, long schemaHash, byte[] payload, Boolean toggleValue, long nowNs) {
            this.actionId = actionId;
            this.schemaHash = schemaHash;
            this.payload = payload == null ? new byte[0] : payload.clone();
            this.toggleValue = toggleValue;
            this.nowNs = nowNs;
        }

        public byte[] payload() {
            return payload.clone();
        }
    }

    /** Action dispatch outcome matching {@code nativeview_widgets::WidgetActionResult}. */
    public static final class WidgetActionResult {
        public enum Kind {
            COMPLETED,
            SCHEMA_MISMATCH,
            PERFORM_HTTP,
            OPEN_APP
        }

        public final Kind kind;
        public final String reloadKind;
        public final OpId opId;
        public final String method;
        public final String path;
        public final String contentType;
        private final byte[] body;
        public final boolean reloadOptimistic;
        public final String route;

        private WidgetActionResult(
                Kind kind,
                String reloadKind,
                OpId opId,
                String method,
                String path,
                String contentType,
                byte[] body,
                boolean reloadOptimistic,
                String route) {
            this.kind = kind;
            this.reloadKind = reloadKind;
            this.opId = opId;
            this.method = method;
            this.path = path;
            this.contentType = contentType;
            this.body = body == null ? new byte[0] : body.clone();
            this.reloadOptimistic = reloadOptimistic;
            this.route = route;
        }

        public static WidgetActionResult completed(String reloadKind) {
            return new WidgetActionResult(Kind.COMPLETED, reloadKind, null, null, null, null, null, false, null);
        }

        public static WidgetActionResult schemaMismatch(String reloadKind) {
            return new WidgetActionResult(Kind.SCHEMA_MISMATCH, reloadKind, null, null, null, null, null, false, null);
        }

        public static WidgetActionResult performHttp(
                OpId opId,
                String reloadKind,
                String method,
                String path,
                String contentType,
                byte[] body,
                boolean reloadOptimistic) {
            return new WidgetActionResult(
                    Kind.PERFORM_HTTP,
                    Objects.requireNonNull(reloadKind, "reloadKind"),
                    Objects.requireNonNull(opId, "opId"),
                    Objects.requireNonNull(method, "method"),
                    Objects.requireNonNull(path, "path"),
                    Objects.requireNonNull(contentType, "contentType"),
                    body,
                    reloadOptimistic,
                    null);
        }

        public static WidgetActionResult openApp(String route) {
            return new WidgetActionResult(
                    Kind.OPEN_APP, null, null, null, null, null, null, false, Objects.requireNonNull(route, "route"));
        }

        public byte[] body() {
            return body.clone();
        }
    }

    /** Transport error classification matching {@code nativeview_widgets::HttpCompletionErrorKind}. */
    public static final class HttpCompletionErrorKind {
        private HttpCompletionErrorKind() {}

        public static final int NONE = 0;
        public static final int NETWORK = 1;
        public static final int TIMEOUT = 2;
        public static final int AUTH = 3;
        public static final int CANCELLED = 4;
        public static final int OTHER = 5;
    }

    /** OS-native HTTP completion payload matching {@code nativeview_widgets::HttpActionCompletion}. */
    public static final class HttpActionCompletion {
        public final OpId opId;
        public final String reloadKind;
        public final int httpStatus;
        public final int errKind;
        private final byte[] body;

        public HttpActionCompletion(OpId opId, String reloadKind, int httpStatus, int errKind, byte[] body) {
            if (errKind < HttpCompletionErrorKind.NONE || errKind > HttpCompletionErrorKind.OTHER) {
                throw new IllegalArgumentException("invalid HttpCompletionErrorKind: " + errKind);
            }
            this.opId = Objects.requireNonNull(opId, "opId");
            this.reloadKind = reloadKind == null ? "" : reloadKind;
            this.httpStatus = httpStatus & 0xFFFF;
            this.errKind = errKind;
            this.body = body == null ? new byte[0] : body.clone();
        }

        public byte[] body() {
            return body.clone();
        }
    }

    /** Installed widget instance metadata matching {@code WidgetsHostSpec::ActiveWidgetInfo}. */
    public static final class ActiveWidgetInfo {
        public final String kind;
        public final int family;
        public final String instanceId;
        public final String configId;

        public ActiveWidgetInfo(String kind, int family, String instanceId, String configId) {
            this.kind = Objects.requireNonNull(kind, "kind");
            this.family = family & 0xFF;
            this.instanceId = Objects.requireNonNull(instanceId, "instanceId");
            this.configId = configId;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof ActiveWidgetInfo)) return false;
            final ActiveWidgetInfo other = (ActiveWidgetInfo) o;
            return family == other.family
                    && kind.equals(other.kind)
                    && instanceId.equals(other.instanceId)
                    && Objects.equals(configId, other.configId);
        }

        @Override
        public int hashCode() {
            return Objects.hash(kind, family, instanceId, configId);
        }

        @Override
        public String toString() {
            return "ActiveWidgetInfo{kind=" + kind + ", family=" + family
                    + ", instanceId=" + instanceId + ", configId=" + configId + '}';
        }
    }

    /** Dismissal timing policy matching {@code WidgetsHostSpec::LiveActivityDismissalPolicy}. */
    public static final class LiveActivityDismissalPolicy {
        private LiveActivityDismissalPolicy() {}

        public static final int DEFAULT = 0;
        public static final int IMMEDIATE = 1;
        public static final int AFTER_DATE = 2;

        public static boolean isValid(int value) {
            return value == DEFAULT || value == IMMEDIATE || value == AFTER_DATE;
        }
    }

    /** One colored progress segment matching {@code WidgetsHostSpec::LiveActivitySegment}. */
    public static final class LiveActivitySegment {
        public final int length;
        public final int colorRgba;

        public LiveActivitySegment(int length, int colorRgba) {
            this.length = length;
            this.colorRgba = colorRgba;
        }

        public int toAndroidArgb() {
            return packedRgbaToArgb(colorRgba);
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof LiveActivitySegment)) return false;
            final LiveActivitySegment other = (LiveActivitySegment) o;
            return length == other.length && colorRgba == other.colorRgba;
        }

        @Override
        public int hashCode() {
            return Objects.hash(length, colorRgba);
        }
    }

    /** Structured summary matching {@code WidgetsHostSpec::LiveActivitySummary}. */
    public static final class LiveActivitySummary {
        public final String title;
        public final String subtitle;
        public final String shortCriticalText;
        public final Float progress;
        public final Integer accentRgba;
        public final List<LiveActivitySegment> segments;
        public final List<LiveUpdateTypes.LiveActivityPoint> points;
        public final Boolean styledByProgress;
        public final String trackerIconUri;
        public final String startIconUri;
        public final String endIconUri;
        public final LiveUpdateTypes.LiveActivityTimer timer;
        public final String url;
        public final List<LiveUpdateTypes.LiveActivityAction> actions;

        public LiveActivitySummary(
                String title,
                String subtitle,
                String shortCriticalText,
                Float progress,
                Integer accentRgba,
                List<LiveActivitySegment> segments) {
            this(title, subtitle, shortCriticalText, progress, accentRgba, segments,
                    null, null, null, null, null, null, null, null);
        }

        public LiveActivitySummary(
                String title,
                String subtitle,
                String shortCriticalText,
                Float progress,
                Integer accentRgba,
                List<LiveActivitySegment> segments,
                List<LiveUpdateTypes.LiveActivityPoint> points,
                Boolean styledByProgress,
                String trackerIconUri,
                String startIconUri,
                String endIconUri,
                LiveUpdateTypes.LiveActivityTimer timer,
                String url,
                List<LiveUpdateTypes.LiveActivityAction> actions) {
            this.title = Objects.requireNonNull(title, "title");
            this.subtitle = subtitle;
            this.shortCriticalText = shortCriticalText;
            this.progress = progress;
            this.accentRgba = accentRgba;
            this.segments = segments == null
                    ? Collections.emptyList()
                    : Collections.unmodifiableList(new ArrayList<>(segments));
            this.points = points == null
                    ? Collections.emptyList()
                    : Collections.unmodifiableList(new ArrayList<>(points));
            this.styledByProgress = styledByProgress;
            this.trackerIconUri = trackerIconUri;
            this.startIconUri = startIconUri;
            this.endIconUri = endIconUri;
            this.timer = timer;
            this.url = url;
            this.actions = actions == null
                    ? Collections.emptyList()
                    : Collections.unmodifiableList(new ArrayList<>(actions));
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof LiveActivitySummary)) return false;
            final LiveActivitySummary other = (LiveActivitySummary) o;
            return title.equals(other.title)
                    && Objects.equals(subtitle, other.subtitle)
                    && Objects.equals(shortCriticalText, other.shortCriticalText)
                    && Objects.equals(progress, other.progress)
                    && Objects.equals(accentRgba, other.accentRgba)
                    && segments.equals(other.segments)
                    && points.equals(other.points)
                    && Objects.equals(styledByProgress, other.styledByProgress)
                    && Objects.equals(trackerIconUri, other.trackerIconUri)
                    && Objects.equals(startIconUri, other.startIconUri)
                    && Objects.equals(endIconUri, other.endIconUri)
                    && Objects.equals(timer, other.timer)
                    && Objects.equals(url, other.url)
                    && actions.equals(other.actions);
        }

        @Override
        public int hashCode() {
            return Objects.hash(
                    title, subtitle, shortCriticalText, progress, accentRgba, segments,
                    points, styledByProgress, trackerIconUri, startIconUri, endIconUri,
                    timer, url, actions);
        }
    }

    /** Request matching {@code WidgetsHostSpec::LiveActivityStartRequest}. */
    public static final class LiveActivityStartRequest {
        public final String kind;
        public final String instanceId;
        public final long rev;
        private final byte[] stateBytes;
        public final Long staleDateEpochS;
        public final double relevanceScore;
        public final LiveActivitySummary summary;

        public LiveActivityStartRequest(
                String kind,
                String instanceId,
                long rev,
                byte[] stateBytes,
                Long staleDateEpochS,
                double relevanceScore,
                LiveActivitySummary summary) {
            this.kind = Objects.requireNonNull(kind, "kind");
            this.instanceId = Objects.requireNonNull(instanceId, "instanceId");
            this.rev = rev;
            this.stateBytes = stateBytes == null ? new byte[0] : stateBytes.clone();
            this.staleDateEpochS = staleDateEpochS;
            this.relevanceScore = relevanceScore;
            this.summary = summary;
        }

        public byte[] stateBytes() {
            return stateBytes.clone();
        }
    }

    /** Request matching {@code WidgetsHostSpec::LiveActivityUpdateRequest}. */
    public static final class LiveActivityUpdateRequest {
        public final String activityId;
        public final long rev;
        private final byte[] stateBytes;
        public final Long staleDateEpochS;
        public final double relevanceScore;
        public final LiveActivitySummary summary;

        public LiveActivityUpdateRequest(
                String activityId,
                long rev,
                byte[] stateBytes,
                Long staleDateEpochS,
                double relevanceScore,
                LiveActivitySummary summary) {
            this.activityId = Objects.requireNonNull(activityId, "activityId");
            this.rev = rev;
            this.stateBytes = stateBytes == null ? new byte[0] : stateBytes.clone();
            this.staleDateEpochS = staleDateEpochS;
            this.relevanceScore = relevanceScore;
            this.summary = summary;
        }

        public byte[] stateBytes() {
            return stateBytes.clone();
        }
    }

    /** Request matching {@code WidgetsHostSpec::LiveActivityEndRequest}. */
    public static final class LiveActivityEndRequest {
        public final String activityId;
        public final long finalRev;
        private final byte[] finalStateBytes;
        public final int dismissalPolicy;
        public final Long dismissAfterEpochS;
        public final LiveActivitySummary summary;

        public LiveActivityEndRequest(
                String activityId,
                long finalRev,
                byte[] finalStateBytes,
                int dismissalPolicy,
                Long dismissAfterEpochS,
                LiveActivitySummary summary) {
            if (!LiveActivityDismissalPolicy.isValid(dismissalPolicy)) {
                throw new IllegalArgumentException("invalid LiveActivityDismissalPolicy: " + dismissalPolicy);
            }
            this.activityId = Objects.requireNonNull(activityId, "activityId");
            this.finalRev = finalRev;
            this.finalStateBytes = finalStateBytes == null ? new byte[0] : finalStateBytes.clone();
            this.dismissalPolicy = dismissalPolicy;
            this.dismissAfterEpochS = dismissAfterEpochS;
            this.summary = summary;
        }

        public byte[] finalStateBytes() {
            return finalStateBytes.clone();
        }
    }
}
