package io.github.nativeview.modules.widgets;

import io.github.nativeview.host.WireCodec;
import io.github.nativeview.host.Xxh64;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/**
 * Pure-JVM {@code nativeview-codec} wire encoders/decoders and deterministic {@code PendingIntent} identity
 * helpers shared across {@code NvWidgetsAndroid} and the JNI test harness.
 */
public final class WidgetWireCodec {
    private static final int TAG_RELOAD_AT_END = 0;
    private static final int TAG_RELOAD_AFTER_EPOCH_S = 1;
    private static final int TAG_RELOAD_NEVER = 2;

    private static final int TAG_RESULT_COMPLETED = 0;
    private static final int TAG_RESULT_SCHEMA_MISMATCH = 1;
    private static final int TAG_RESULT_PERFORM_HTTP = 2;
    private static final int TAG_RESULT_OPEN_APP = 3;

    private WidgetWireCodec() {}

    /**
     * Deterministic {@code PendingIntent} request code {@code hash(widgetId, nodeIdx, actionId)}
     * (single-family overload).
     */
    public static int requestCodeFor(int widgetId, int nodeIdx, long actionId) {
        return requestCodeFor(widgetId, -1, nodeIdx, actionId);
    }

    /**
     * Deterministic {@code PendingIntent} request code {@code hash(widgetId, family, nodeIdx, actionId)}
     * preventing Android from colliding distinct buttons, widgets, or responsive {@code SizeF} variants.
     */
    public static int requestCodeFor(int widgetId, int family, int nodeIdx, long actionId) {
        final byte[] buf = new byte[20];
        WireCodec.putU32(buf, 0, widgetId);
        WireCodec.putU32(buf, 4, family);
        WireCodec.putU32(buf, 8, nodeIdx);
        putLe64(buf, 12, actionId);
        final long h = Xxh64.hash(buf, 0, buf.length, 0x9E37_79B9_7F4A_7C15L);
        return (int) (h ^ (h >>> 32));
    }

    /** Unique action data URI {@code nv-widget://action/<widgetId>/<unsignedActionId>/<nodeIdx>}. */
    public static String actionDataUri(int widgetId, long actionId, int nodeIdx) {
        return "nv-widget://action/" + widgetId + "/" + Long.toUnsignedString(actionId) + "/" + nodeIdx;
    }

    /** Family-scoped unique action data URI preventing {@code FLAG_UPDATE_CURRENT} collisions across {@code SizeF} trees. */
    public static String actionDataUri(int widgetId, int family, long actionId, int nodeIdx) {
        if (family < 0) return actionDataUri(widgetId, actionId, nodeIdx);
        return "nv-widget://action/" + widgetId + "/" + family + "/" + Long.toUnsignedString(actionId) + "/" + nodeIdx;
    }

    /**
     * Validates a 4-byte-aligned {@code WidgetActionPayload} resource buffer
     * ({@code [byte_len: u32 LE, payload..., 0-padding]}) and returns the exact unpadded payload.
     *
     * @return decoded payload bytes, or {@code null} when malformed, oversized, or non-zero-padded.
     */
    public static byte[] decodeCanonicalActionPayload(byte[] rawLeBytes) {
        if (rawLeBytes == null || rawLeBytes.length < 4 || (rawLeBytes.length & 3) != 0) {
            return null;
        }
        final int byteLen = new WireCodec.Reader(rawLeBytes).readU32();
        if (byteLen < 0 || byteLen > WidgetTypes.MAX_ACTION_PAYLOAD_BYTES) {
            return null;
        }
        final int expectedTotal = 4 + ((byteLen + 3) & ~3);
        if (rawLeBytes.length != expectedTotal) {
            return null;
        }
        for (int i = 4 + byteLen; i < rawLeBytes.length; i++) {
            if (rawLeBytes[i] != 0) {
                return null;
            }
        }
        return Arrays.copyOfRange(rawLeBytes, 4, 4 + byteLen);
    }

    /** Encodes a canonical 4-byte-aligned {@code WidgetActionPayload} resource (used in tests & builders). */
    public static byte[] encodeCanonicalActionPayload(byte[] payload) {
        final byte[] bytes = payload == null ? new byte[0] : payload;
        if (bytes.length > WidgetTypes.MAX_ACTION_PAYLOAD_BYTES) {
            throw new IllegalArgumentException("action payload exceeds " + WidgetTypes.MAX_ACTION_PAYLOAD_BYTES);
        }
        final int total = 4 + ((bytes.length + 3) & ~3);
        final byte[] out = new byte[total];
        WireCodec.putU32(out, 0, bytes.length);
        System.arraycopy(bytes, 0, out, 4, bytes.length);
        return out;
    }

    public static byte[] encodeTimelineMeta(WidgetTypes.WidgetTimelineMeta meta) {
        if (meta.entries.size() > WireCodec.DEFAULT_MAX_ITEMS) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.CODEC.code, "timeline entries exceed cap: " + meta.entries.size());
        }
        final WireCodec.Writer w = new WireCodec.Writer();
        w.putU32(meta.entries.size());
        for (WidgetTypes.WidgetTimelineEntry e : meta.entries) {
            w.putI64(e.effectiveEpochS);
            w.putF32(e.relevanceScore);
            w.putBytes(e.stateBytes());
        }
        switch (meta.reloadPolicy.kind) {
            case AT_END:
                w.putU8(TAG_RELOAD_AT_END);
                break;
            case AFTER_EPOCH_S:
                w.putU8(TAG_RELOAD_AFTER_EPOCH_S);
                w.putI64(meta.reloadPolicy.afterEpochS);
                break;
            case NEVER:
                w.putU8(TAG_RELOAD_NEVER);
                break;
        }
        return w.toByteArray();
    }

    public static WidgetTypes.WidgetTimelineMeta decodeTimelineMeta(byte[] bytes) {
        final WireCodec.Reader r = new WireCodec.Reader(bytes);
        final int count = readBoundedCount(r, 16);
        final List<WidgetTypes.WidgetTimelineEntry> entries = new ArrayList<>(Math.min(count, 64));
        for (int i = 0; i < count; i++) {
            final long epochS = r.readI64();
            final float relevance = r.readF32();
            final byte[] state = r.readBytes();
            entries.add(new WidgetTypes.WidgetTimelineEntry(epochS, relevance, state));
        }
        final int tag = r.readU8();
        final WidgetTypes.WidgetReloadPolicy policy;
        switch (tag) {
            case TAG_RELOAD_AT_END:
                policy = WidgetTypes.WidgetReloadPolicy.atEnd();
                break;
            case TAG_RELOAD_AFTER_EPOCH_S:
                policy = WidgetTypes.WidgetReloadPolicy.afterEpochS(r.readI64());
                break;
            case TAG_RELOAD_NEVER:
                policy = WidgetTypes.WidgetReloadPolicy.never();
                break;
            default:
                throw new WireCodec.DirectException(WireCodec.ModStatus.CODEC.code, "invalid reload policy tag " + tag);
        }
        r.requireEnd();
        return new WidgetTypes.WidgetTimelineMeta(entries, policy);
    }

    public static byte[] encodeConfigOptions(List<WidgetTypes.WidgetConfigOption> options) {
        if (options.size() > WireCodec.DEFAULT_MAX_ITEMS) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.CODEC.code, "config options exceed cap: " + options.size());
        }
        final WireCodec.Writer w = new WireCodec.Writer();
        w.putU32(options.size());
        for (WidgetTypes.WidgetConfigOption o : options) {
            w.putStr(o.id);
            w.putStr(o.title);
            if (o.subtitle != null) {
                w.putBool(true);
                w.putStr(o.subtitle);
            } else {
                w.putBool(false);
            }
        }
        return w.toByteArray();
    }

    public static List<WidgetTypes.WidgetConfigOption> decodeConfigOptions(byte[] bytes) {
        final WireCodec.Reader r = new WireCodec.Reader(bytes);
        final int count = readBoundedCount(r, 9);
        final List<WidgetTypes.WidgetConfigOption> out = new ArrayList<>(Math.min(count, 64));
        for (int i = 0; i < count; i++) {
            final String id = r.readStr();
            final String title = r.readStr();
            final String subtitle = r.readBool() ? r.readStr() : null;
            out.add(new WidgetTypes.WidgetConfigOption(id, title, subtitle));
        }
        r.requireEnd();
        return out;
    }

    public static byte[] encodeActionRequest(WidgetTypes.WidgetActionRequest req) {
        final WireCodec.Writer w = new WireCodec.Writer();
        w.putU64(req.actionId);
        w.putU64(req.schemaHash);
        w.putBytes(req.payload());
        if (req.toggleValue != null) {
            w.putBool(true);
            w.putBool(req.toggleValue);
        } else {
            w.putBool(false);
        }
        w.putU64(req.nowNs);
        return w.toByteArray();
    }

    public static WidgetTypes.WidgetActionRequest decodeActionRequest(byte[] bytes) {
        final WireCodec.Reader r = new WireCodec.Reader(bytes);
        final long actionId = r.readU64();
        final long schemaHash = r.readU64();
        final byte[] payload = r.readBytes();
        final Boolean toggleValue = r.readBool() ? r.readBool() : null;
        final long nowNs = r.readU64();
        r.requireEnd();
        return new WidgetTypes.WidgetActionRequest(actionId, schemaHash, payload, toggleValue, nowNs);
    }

    public static byte[] encodeActionResult(WidgetTypes.WidgetActionResult result) {
        final WireCodec.Writer w = new WireCodec.Writer();
        switch (result.kind) {
            case COMPLETED:
                w.putU8(TAG_RESULT_COMPLETED);
                putOptStr(w, result.reloadKind);
                break;
            case SCHEMA_MISMATCH:
                w.putU8(TAG_RESULT_SCHEMA_MISMATCH);
                putOptStr(w, result.reloadKind);
                break;
            case PERFORM_HTTP:
                w.putU8(TAG_RESULT_PERFORM_HTTP);
                putOpId(w, result.opId);
                w.putStr(result.reloadKind);
                w.putStr(result.method);
                w.putStr(result.path);
                w.putStr(result.contentType);
                w.putBytes(result.body());
                w.putBool(result.reloadOptimistic);
                break;
            case OPEN_APP:
                w.putU8(TAG_RESULT_OPEN_APP);
                w.putStr(result.route);
                break;
        }
        return w.toByteArray();
    }

    public static WidgetTypes.WidgetActionResult decodeActionResult(byte[] bytes) {
        final WireCodec.Reader r = new WireCodec.Reader(bytes);
        final int tag = r.readU8();
        final WidgetTypes.WidgetActionResult res;
        switch (tag) {
            case TAG_RESULT_COMPLETED:
                res = WidgetTypes.WidgetActionResult.completed(readOptStr(r));
                break;
            case TAG_RESULT_SCHEMA_MISMATCH:
                res = WidgetTypes.WidgetActionResult.schemaMismatch(readOptStr(r));
                break;
            case TAG_RESULT_PERFORM_HTTP: {
                final WidgetTypes.OpId opId = readOpId(r);
                final String reloadKind = r.readStr();
                final String method = r.readStr();
                final String path = r.readStr();
                final String contentType = r.readStr();
                final byte[] body = r.readBytes();
                final boolean reloadOptimistic = r.readBool();
                res = WidgetTypes.WidgetActionResult.performHttp(
                        opId, reloadKind, method, path, contentType, body, reloadOptimistic);
                break;
            }
            case TAG_RESULT_OPEN_APP:
                res = WidgetTypes.WidgetActionResult.openApp(r.readStr());
                break;
            default:
                throw new WireCodec.DirectException(WireCodec.ModStatus.CODEC.code, "invalid action result tag " + tag);
        }
        r.requireEnd();
        return res;
    }

    public static byte[] encodeHttpActionCompletion(WidgetTypes.HttpActionCompletion c) {
        if (c.errKind < WidgetTypes.HttpCompletionErrorKind.NONE
                || c.errKind > WidgetTypes.HttpCompletionErrorKind.OTHER) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.CODEC.code, "invalid HttpCompletionErrorKind " + c.errKind);
        }
        final WireCodec.Writer w = new WireCodec.Writer();
        putOpId(w, c.opId);
        w.putStr(c.reloadKind);
        w.putU16(c.httpStatus);
        w.putU8(c.errKind);
        w.putBytes(c.body());
        return w.toByteArray();
    }

    public static WidgetTypes.HttpActionCompletion decodeHttpActionCompletion(byte[] bytes) {
        final WireCodec.Reader r = new WireCodec.Reader(bytes);
        final WidgetTypes.OpId opId = readOpId(r);
        final String reloadKind = r.readStr();
        final int httpStatus = r.readU16();
        final int errKind = r.readU8();
        if (errKind > WidgetTypes.HttpCompletionErrorKind.OTHER) {
            throw new WireCodec.DirectException(WireCodec.ModStatus.CODEC.code, "invalid HttpCompletionErrorKind " + errKind);
        }
        final byte[] body = r.readBytes();
        r.requireEnd();
        return new WidgetTypes.HttpActionCompletion(opId, reloadKind, httpStatus, errKind, body);
    }

    public static byte[] encodeLiveActivityStartRequest(WidgetTypes.LiveActivityStartRequest req) {
        final WireCodec.Writer w = new WireCodec.Writer();
        w.putStr(req.kind);
        w.putStr(req.instanceId);
        w.putU64(req.rev);
        w.putBytes(req.stateBytes());
        putOptI64(w, req.staleDateEpochS);
        w.putF64(req.relevanceScore);
        putOptLiveActivitySummary(w, req.summary);
        return w.toByteArray();
    }

    public static WidgetTypes.LiveActivityStartRequest decodeLiveActivityStartRequest(byte[] bytes) {
        if (bytes == null) {
            throw new WireCodec.DirectException(WireCodec.ModStatus.CODEC.code, "null LiveActivityStartRequest wire bytes");
        }
        final WireCodec.Reader r = new WireCodec.Reader(bytes);
        final String kind = r.readStr();
        final String instanceId = r.readStr();
        final long rev = r.readU64();
        final byte[] stateBytes = r.readBytes();
        final Long staleDateEpochS = readOptI64(r);
        final double relevanceScore = r.readF64();
        final WidgetTypes.LiveActivitySummary summary = readOptLiveActivitySummary(r);
        r.requireEnd();
        return new WidgetTypes.LiveActivityStartRequest(
                kind, instanceId, rev, stateBytes, staleDateEpochS, relevanceScore, summary);
    }

    public static byte[] encodeLiveActivityUpdateRequest(WidgetTypes.LiveActivityUpdateRequest req) {
        final WireCodec.Writer w = new WireCodec.Writer();
        w.putStr(req.activityId);
        w.putU64(req.rev);
        w.putBytes(req.stateBytes());
        putOptI64(w, req.staleDateEpochS);
        w.putF64(req.relevanceScore);
        putOptLiveActivitySummary(w, req.summary);
        return w.toByteArray();
    }

    public static WidgetTypes.LiveActivityUpdateRequest decodeLiveActivityUpdateRequest(byte[] bytes) {
        if (bytes == null) {
            throw new WireCodec.DirectException(WireCodec.ModStatus.CODEC.code, "null LiveActivityUpdateRequest wire bytes");
        }
        final WireCodec.Reader r = new WireCodec.Reader(bytes);
        final String activityId = r.readStr();
        final long rev = r.readU64();
        final byte[] stateBytes = r.readBytes();
        final Long staleDateEpochS = readOptI64(r);
        final double relevanceScore = r.readF64();
        final WidgetTypes.LiveActivitySummary summary = readOptLiveActivitySummary(r);
        r.requireEnd();
        return new WidgetTypes.LiveActivityUpdateRequest(
                activityId, rev, stateBytes, staleDateEpochS, relevanceScore, summary);
    }

    public static byte[] encodeLiveActivityEndRequest(WidgetTypes.LiveActivityEndRequest req) {
        final WireCodec.Writer w = new WireCodec.Writer();
        w.putStr(req.activityId);
        w.putU64(req.finalRev);
        w.putBytes(req.finalStateBytes());
        w.putU8(req.dismissalPolicy);
        putOptI64(w, req.dismissAfterEpochS);
        putOptLiveActivitySummary(w, req.summary);
        return w.toByteArray();
    }

    public static WidgetTypes.LiveActivityEndRequest decodeLiveActivityEndRequest(byte[] bytes) {
        if (bytes == null) {
            throw new WireCodec.DirectException(WireCodec.ModStatus.CODEC.code, "null LiveActivityEndRequest wire bytes");
        }
        final WireCodec.Reader r = new WireCodec.Reader(bytes);
        final String activityId = r.readStr();
        final long finalRev = r.readU64();
        final byte[] finalStateBytes = r.readBytes();
        final int dismissalPolicy = r.readU8();
        if (!WidgetTypes.LiveActivityDismissalPolicy.isValid(dismissalPolicy)) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.CODEC.code, "invalid LiveActivityDismissalPolicy: " + dismissalPolicy);
        }
        final Long dismissAfterEpochS = readOptI64(r);
        final WidgetTypes.LiveActivitySummary summary = readOptLiveActivitySummary(r);
        r.requireEnd();
        return new WidgetTypes.LiveActivityEndRequest(
                activityId, finalRev, finalStateBytes, dismissalPolicy, dismissAfterEpochS, summary);
    }

    public static byte[] encodeLiveActivityCapabilities(LiveUpdateTypes.LiveActivityCapabilities caps) {
        final WireCodec.Writer w = new WireCodec.Writer();
        w.putBool(caps.supported);
        w.putBool(caps.enabled);
        w.putBool(caps.promotedEnabled);
        w.putBool(caps.supportsProgressStyle);
        w.putBool(caps.supportsRemotePush);
        w.putU8(0);
        w.putU8(0);
        w.putU8(0);
        return w.toByteArray();
    }

    public static byte[] encodeActiveLiveActivities(List<LiveUpdateTypes.ActiveLiveActivityInfo> list) {
        if (list.size() > WireCodec.DEFAULT_MAX_ITEMS) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.CODEC.code, "active live activities exceed cap: " + list.size());
        }
        final WireCodec.Writer w = new WireCodec.Writer();
        w.putU32(list.size());
        for (LiveUpdateTypes.ActiveLiveActivityInfo info : list) {
            w.putStr(info.activityId);
            w.putStr(info.kind);
            w.putU64(info.rev);
            w.putBool(info.isPromoted);
        }
        return w.toByteArray();
    }

    static void putOptLiveActivitySummary(WireCodec.Writer w, WidgetTypes.LiveActivitySummary summary) {
        if (summary == null) {
            w.putBool(false);
            return;
        }
        w.putBool(true);
        w.putStr(summary.title);
        putOptStr(w, summary.subtitle);
        putOptStr(w, summary.shortCriticalText);
        if (summary.progress != null) {
            w.putBool(true);
            w.putF32(summary.progress);
        } else {
            w.putBool(false);
        }
        if (summary.accentRgba != null) {
            w.putBool(true);
            w.putU32(summary.accentRgba);
        } else {
            w.putBool(false);
        }
        if (summary.segments.size() > WireCodec.DEFAULT_MAX_ITEMS) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.CODEC.code, "live activity segments exceed cap: " + summary.segments.size());
        }
        w.putU32(summary.segments.size());
        for (WidgetTypes.LiveActivitySegment seg : summary.segments) {
            w.putU32(seg.length);
            w.putU32(seg.colorRgba);
        }
        if (summary.points.size() > WireCodec.DEFAULT_MAX_ITEMS) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.CODEC.code, "live activity points exceed cap: " + summary.points.size());
        }
        w.putU32(summary.points.size());
        for (LiveUpdateTypes.LiveActivityPoint pt : summary.points) {
            w.putF32(pt.position);
            if (pt.colorRgba != null) {
                w.putBool(true);
                w.putU32(pt.colorRgba);
            } else {
                w.putBool(false);
            }
        }
        if (summary.styledByProgress != null) {
            w.putBool(true);
            w.putBool(summary.styledByProgress);
        } else {
            w.putBool(false);
        }
        putOptStr(w, summary.trackerIconUri);
        putOptStr(w, summary.startIconUri);
        putOptStr(w, summary.endIconUri);
        if (summary.timer != null) {
            w.putBool(true);
            w.putI64(summary.timer.targetUnixMs);
            w.putBool(summary.timer.countDown);
        } else {
            w.putBool(false);
        }
        putOptStr(w, summary.url);
        if (summary.actions.size() > WireCodec.DEFAULT_MAX_ITEMS) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.CODEC.code, "live activity actions exceed cap: " + summary.actions.size());
        }
        w.putU32(summary.actions.size());
        for (LiveUpdateTypes.LiveActivityAction action : summary.actions) {
            w.putStr(action.id);
            w.putStr(action.label);
            putOptStr(w, action.url);
            w.putBool(action.foreground);
        }
    }

    static WidgetTypes.LiveActivitySummary readOptLiveActivitySummary(WireCodec.Reader r) {
        r.enterDepth();
        try {
            if (!r.readBool()) {
                return null;
            }
            final String title = r.readStr();
            final String subtitle = readOptStr(r);
            final String shortCriticalText = readOptStr(r);
            final Float progress = r.readBool() ? r.readF32() : null;
            final Integer accentRgba = r.readBool() ? r.readU32() : null;
            final int segCount = readBoundedCount(r, 8);
            final List<WidgetTypes.LiveActivitySegment> segments = new ArrayList<>(Math.min(segCount, 64));
            for (int i = 0; i < segCount; i++) {
                final int length = r.readU32();
                final int colorRgba = r.readU32();
                segments.add(new WidgetTypes.LiveActivitySegment(length, colorRgba));
            }
            final int ptCount = readBoundedCount(r, 5);
            final List<LiveUpdateTypes.LiveActivityPoint> points = new ArrayList<>(Math.min(ptCount, 64));
            for (int i = 0; i < ptCount; i++) {
                final float pos = r.readF32();
                final Integer colorRgba = r.readBool() ? r.readU32() : null;
                points.add(new LiveUpdateTypes.LiveActivityPoint(pos, colorRgba));
            }
            final Boolean styledByProgress = r.readBool() ? r.readBool() : null;
            final String trackerIconUri = readOptStr(r);
            final String startIconUri = readOptStr(r);
            final String endIconUri = readOptStr(r);
            final LiveUpdateTypes.LiveActivityTimer timer = r.readBool()
                    ? new LiveUpdateTypes.LiveActivityTimer(r.readI64(), r.readBool())
                    : null;
            final String url = readOptStr(r);
            final int actCount = readBoundedCount(r, 10);
            final List<LiveUpdateTypes.LiveActivityAction> actions = new ArrayList<>(Math.min(actCount, 16));
            for (int i = 0; i < actCount; i++) {
                final String id = r.readStr();
                final String label = r.readStr();
                final String actUrl = readOptStr(r);
                final boolean foreground = r.readBool();
                actions.add(new LiveUpdateTypes.LiveActivityAction(id, label, actUrl, foreground));
            }
            return new WidgetTypes.LiveActivitySummary(
                    title, subtitle, shortCriticalText, progress, accentRgba, segments,
                    points, styledByProgress, trackerIconUri, startIconUri, endIconUri,
                    timer, url, actions);
        } finally {
            r.leaveDepth();
        }
    }

    private static void putOptI64(WireCodec.Writer w, Long value) {
        if (value != null) {
            w.putBool(true);
            w.putI64(value);
        } else {
            w.putBool(false);
        }
    }

    private static Long readOptI64(WireCodec.Reader r) {
        r.enterDepth();
        try {
            return r.readBool() ? r.readI64() : null;
        } finally {
            r.leaveDepth();
        }
    }

    private static void putOpId(WireCodec.Writer w, WidgetTypes.OpId opId) {
        w.putU64(opId.hlcNs);
        w.putU32(opId.logicalSeq);
        w.putU32(opId.writerNonce);
    }

    private static WidgetTypes.OpId readOpId(WireCodec.Reader r) {
        final long hlcNs = r.readU64();
        final int logicalSeq = r.readU32();
        final int writerNonce = r.readU32();
        return new WidgetTypes.OpId(hlcNs, logicalSeq, writerNonce);
    }

    private static void putOptStr(WireCodec.Writer w, String value) {
        if (value != null) {
            w.putBool(true);
            w.putStr(value);
        } else {
            w.putBool(false);
        }
    }

    private static String readOptStr(WireCodec.Reader r) {
        return r.readBool() ? r.readStr() : null;
    }

    private static int readBoundedCount(WireCodec.Reader r, int minElemBytes) {
        final int count = r.readU32();
        if (count < 0 || count > WireCodec.DEFAULT_MAX_ITEMS
                || (minElemBytes > 0 && count > r.remaining() / minElemBytes)) {
            throw new WireCodec.DirectException(WireCodec.ModStatus.CODEC.code, "count exceeds cap: " + count);
        }
        return count;
    }

    private static void putLe64(byte[] out, int off, long v) {
        WireCodec.putU32(out, off, (int) v);
        WireCodec.putU32(out, off + 4, (int) (v >>> 32));
    }
}
