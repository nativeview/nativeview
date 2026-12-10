package io.github.nativeview.modules.widgets.jni;

import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.WireCodec;
import io.github.nativeview.host.generated.NvJniFrame;
import io.github.nativeview.modules.widgets.NvWidgetsHost;
import io.github.nativeview.modules.widgets.generated.NvWidgetsTables;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.widgets.NvWidgetsNativeBridge;
import io.github.nativeview.modules.widgets.WidgetTypes;
import io.github.nativeview.modules.widgets.WidgetWireCodec;
import java.nio.ByteBuffer;
import java.util.Arrays;
import java.util.List;

/**
 * Live JVM {@code -Xcheck:jni} verification of {@code Core.cpp} + {@code JniFramePacker}
 * against {@code mock_widgets_provider.cpp}.
 */
public final class WidgetsJniTest {
    private static native int nativeLiveOwnedBufferCount();
    private static native int nativeExerciseHostLiveActivityRoundTrip();
    private static native int nativeEmittedWidgetsChangedCount();

    public static void main(String[] args) {
        System.loadLibrary("nv_widgets_jni_test");

        // 1. configureContainer
        checkEq(NvRuntimeAbi.STATUS_OK, NvWidgetsNativeBridge.nativeConfigureContainer("/tmp/nv-widgets-test"),
                "configureContainer valid");
        checkEq(NvRuntimeAbi.STATUS_INVALID_ARG, NvWidgetsNativeBridge.nativeConfigureContainer(""),
                "configureContainer empty");
        checkEq(NvRuntimeAbi.STATUS_INVALID_ARG, NvWidgetsNativeBridge.nativeConfigureContainer(null),
                "configureContainer null");

        // 2. getTimeline
        final int[] status = new int[1];
        final byte[] metaBytes = NvWidgetsNativeBridge.nativeGetTimeline(
                "todos", WidgetTypes.WidgetFamily.SYSTEM_MEDIUM, new byte[0], status);
        checkEq(NvRuntimeAbi.STATUS_OK, status[0], "getTimeline status");
        final WidgetTypes.WidgetTimelineMeta meta = WidgetWireCodec.decodeTimelineMeta(metaBytes);
        checkEq(2, meta.entries.size(), "timeline entry count");
        checkEq(1700000000L, meta.entries.get(0).effectiveEpochS, "entry 0 epoch");
        checkEq(WidgetTypes.WidgetReloadPolicy.Kind.AFTER_EPOCH_S, meta.reloadPolicy.kind, "reload policy kind");
        checkEq(1700001200L, meta.reloadPolicy.afterEpochS, "reload policy afterEpochS");

        // 3. listConfigOptions
        final byte[] optsAllBytes = NvWidgetsNativeBridge.nativeListConfigOptions("todos", null, status);
        checkEq(NvRuntimeAbi.STATUS_OK, status[0], "listConfigOptions all");
        final List<WidgetTypes.WidgetConfigOption> optsAll = WidgetWireCodec.decodeConfigOptions(optsAllBytes);
        checkEq(2, optsAll.size(), "all options count");
        checkEq("inbox", optsAll.get(0).id, "opt 0 id");
        checkEq("Active sprint", optsAll.get(1).subtitle, "opt 1 subtitle");

        final byte[] optsWorkBytes = NvWidgetsNativeBridge.nativeListConfigOptions("todos", "work", status);
        checkEq(NvRuntimeAbi.STATUS_OK, status[0], "listConfigOptions filtered");
        checkEq(1, WidgetWireCodec.decodeConfigOptions(optsWorkBytes).size(), "filtered options count");

        // 4. dispatchAction (PerformHttp) + completeHttpAction
        final WidgetTypes.WidgetActionRequest req = new WidgetTypes.WidgetActionRequest(
                0x1122334455667788L, 0x8877665544332211L, new byte[] {1, 2}, Boolean.TRUE, 100L);
        final byte[] dispBytes = NvWidgetsNativeBridge.nativeDispatchAction(
                WidgetWireCodec.encodeActionRequest(req), status);
        checkEq(NvRuntimeAbi.STATUS_OK, status[0], "dispatchAction status");
        final WidgetTypes.WidgetActionResult disp = WidgetWireCodec.decodeActionResult(dispBytes);
        checkEq(WidgetTypes.WidgetActionResult.Kind.PERFORM_HTTP, disp.kind, "dispatch result kind");
        checkEq("POST", disp.method, "http method");
        checkEq("/rpc/complete", disp.path, "http path");
        checkEq(true, disp.reloadOptimistic, "reload optimistic");

        final WidgetTypes.HttpActionCompletion completion = new WidgetTypes.HttpActionCompletion(
                disp.opId, disp.reloadKind, 200, WidgetTypes.HttpCompletionErrorKind.NONE, new byte[0]);
        final byte[] doneBytes = NvWidgetsNativeBridge.nativeCompleteHttpAction(
                WidgetWireCodec.encodeHttpActionCompletion(completion), status);
        checkEq(NvRuntimeAbi.STATUS_OK, status[0], "completeHttpAction status");
        final WidgetTypes.WidgetActionResult done = WidgetWireCodec.decodeActionResult(doneBytes);
        checkEq(WidgetTypes.WidgetActionResult.Kind.COMPLETED, done.kind, "complete kind");
        checkEq("todos", done.reloadKind, "complete reloadKind");

        // 5. Scoped batchBegin -> batchRender (2 entries reusing JniFramePacker) -> batchResourcePayload -> batchEnd
        final long batch = NvWidgetsNativeBridge.nativeBatchBegin(
                "todos", WidgetTypes.WidgetFamily.SYSTEM_MEDIUM, new byte[0], status);
        checkEq(NvRuntimeAbi.STATUS_OK, status[0], "batchBegin status");
        if (batch == 0L) throw new AssertionError("expected non-zero batch handle");

        final long[] header = new long[NvJniFrame.HEADER_LEN];
        final ByteBuffer[] slabs = new ByteBuffer[NvJniFrame.SLABS_LEN];
        final SceneReader reader = new SceneReader();
        try {
            for (int frame = 1; frame <= 2; frame++) {
                final int rc = NvWidgetsNativeBridge.nativeBatchRender(
                        batch, 1700000000L + frame * 60L, new byte[] {(byte) frame}, header, slabs);
                checkEq(NvRuntimeAbi.STATUS_OK, rc, "batchRender status frame " + frame);
                reader.attach(header, slabs);
                checkEq((long) frame, reader.frameId(), "monotonic frameId");
                checkEq(3, reader.nodeCapacity(), "nodeCapacity");

                final TableReader textTable = reader.findTable(NvTables.Text.KEY);
                final int tRow = reader.rowOf(textTable, 2);
                checkEq("Hello JNI Widget", reader.text(textTable, tRow, NvTables.Text.TEXT), "text content");

                final TableReader styleTable = reader.findTable(NvWidgetsTables.WidgetStyle.KEY);
                final int sRow = reader.rowOf(styleTable, 2);
                checkEq(WidgetTypes.WIDGET_STYLE_ACCENTABLE,
                        styleTable.u32(sRow, NvWidgetsTables.WidgetStyle.STYLE_FLAGS), "widget style flags");

                final TableReader actionTable = reader.findTable(NvWidgetsTables.WidgetAction.KEY);
                final int aRow = reader.rowOf(actionTable, 2);
                checkEq(0x1122334455667788L, actionTable.u64(aRow, NvWidgetsTables.WidgetAction.ACTION_ID), "action id");
                checkEq("/items/42", reader.text(actionTable, aRow, NvWidgetsTables.WidgetAction.ROUTE), "action route");
                final int resId = actionTable.u32(aRow, NvWidgetsTables.WidgetAction.PAYLOAD);
                checkEq(7, resId, "payload res id");

                // Borrowed resource payload copy (must NEVER trigger nv_widget_free_buffer!)
                final long[] outKind = new long[1];
                final byte[] rawRes = NvWidgetsNativeBridge.nativeBatchResourcePayload(batch, resId, outKind, status);
                checkEq(NvRuntimeAbi.STATUS_OK, status[0], "batchResourcePayload status");
                checkEq(NvWidgetsTables.WidgetAction.PAYLOAD_RESOURCE_KIND.value(), outKind[0], "payload resource kind");
                final byte[] payload = WidgetWireCodec.decodeCanonicalActionPayload(rawRes);
                final byte[] expectedPayload = new byte[] {(byte) 0xAA, (byte) 0xBB, (byte) 0xCC, (byte) 0xDD, (byte) 0xEE};
                if (!Arrays.equals(expectedPayload, payload)) {
                    throw new AssertionError("payload mismatch: " + Arrays.toString(payload));
                }

                // Missing resource id returns NOT_FOUND cleanly
                final byte[] missing = NvWidgetsNativeBridge.nativeBatchResourcePayload(batch, 999, outKind, status);
                checkEq(NvRuntimeAbi.STATUS_NOT_FOUND, status[0], "missing resource status");
                if (missing != null) throw new AssertionError("expected null for missing resource");

                reader.detach();
            }
        } finally {
            reader.detach();
            NvWidgetsNativeBridge.nativeBatchEnd(batch);
        }

        // 6. Wrong-thread batch access, invalid handles, embedded-NUL strings, and packer recovery under -Xcheck:jni.
        checkEq(NvRuntimeAbi.STATUS_INVALID_ARG, NvWidgetsNativeBridge.nativeConfigureContainer("bad\0dir"),
                "configureContainer embedded NUL");
        final long batch2 = NvWidgetsNativeBridge.nativeBatchBegin(
                "todos", WidgetTypes.WidgetFamily.SYSTEM_SMALL, new byte[0], status);
        checkEq(NvRuntimeAbi.STATUS_OK, status[0], "batch2 begin");
        try {
            // Non-owner thread must be rejected cleanly without corrupting batch2.
            final int[] wrongThreadRc = new int[1];
            final Thread other = new Thread(() -> {
                wrongThreadRc[0] = NvWidgetsNativeBridge.nativeBatchRender(
                        batch2, 1700000000L, new byte[0], new long[NvJniFrame.HEADER_LEN], new ByteBuffer[NvJniFrame.SLABS_LEN]);
                NvWidgetsNativeBridge.nativeBatchEnd(batch2); // must NOT destroy owner's batch
            });
            other.start();
            try {
                other.join();
            } catch (InterruptedException e) {
                throw new AssertionError(e);
            }
            checkEq(NvRuntimeAbi.STATUS_INVALID_ARG, wrongThreadRc[0], "wrong-thread batchRender rejected");

            // Short slabs array triggers failure; subsequent valid render on owner thread recovers cleanly!
            checkEq(NvRuntimeAbi.STATUS_INVALID_ARG,
                    NvWidgetsNativeBridge.nativeBatchRender(batch2, 1700000000L, new byte[0], header, new ByteBuffer[1]),
                    "short slabs rejected");
            checkEq(NvRuntimeAbi.STATUS_OK,
                    NvWidgetsNativeBridge.nativeBatchRender(batch2, 1700000000L, new byte[0], header, slabs),
                    "owner thread recovers after failure");
        } finally {
            NvWidgetsNativeBridge.nativeBatchEnd(batch2);
        }
        // Closed handle rejected cleanly.
        checkEq(NvRuntimeAbi.STATUS_INVALID_ARG,
                NvWidgetsNativeBridge.nativeBatchRender(batch2, 1700000000L, new byte[0], header, slabs),
                "closed batch handle rejected");

        // 7. Direct-FFI Host.cpp JNI round-trip: Live Activity start/update/end (summary + segments) + error mapping.
        NvWidgetsHost.resetTestState();
        checkEq(WireCodec.ModStatus.OK.code, NvWidgetsHost.nativeRegisterHost(), "host nativeRegisterHost");
        try {
            checkEq(WireCodec.ModStatus.OK.code, nativeExerciseHostLiveActivityRoundTrip(),
                    "host live activity C++->Java JNI round-trip");

            checkEq(2, NvWidgetsHost.reloadKinds.size(), "reloadTimelines call count");
            checkEq("todos", NvWidgetsHost.reloadKinds.get(0), "reloadTimelines Some(kind)");
            checkEq(null, NvWidgetsHost.reloadKinds.get(1), "reloadTimelines None");

            // Verify C++ -> Java wire parity for LiveActivityStartRequest + LiveActivitySummary + segments.
            checkEq(1, NvWidgetsHost.starts.size(), "startLiveActivity count");
            final WidgetTypes.LiveActivityStartRequest startReq = NvWidgetsHost.starts.get(0);
            checkEq("daytime", startReq.kind, "start kind");
            checkEq("berlin", startReq.instanceId, "start instanceId");
            checkEq(1L, startReq.rev, "start rev");
            if (!Arrays.equals(new byte[] {0x10, 0x20, 0x30}, startReq.stateBytes())) {
                throw new AssertionError("start stateBytes mismatch");
            }
            checkEq(1700003600L, startReq.staleDateEpochS, "start staleDateEpochS");
            checkEq(95.5, startReq.relevanceScore, "start relevanceScore");
            if (startReq.summary == null) throw new AssertionError("start summary must be non-null");
            checkEq("Daytime Progress", startReq.summary.title, "start summary title");
            checkEq("Golden hour in 18 min", startReq.summary.subtitle, "start summary subtitle");
            checkEq("18m", startReq.summary.shortCriticalText, "start summary shortCriticalText");
            checkEq(0.70f, startReq.summary.progress, "start summary progress");
            checkEq(0xF59E0BFF, startReq.summary.accentRgba, "start summary accentRgba");
            checkEq(2, startReq.summary.segments.size(), "start segment count");
            checkEq(70, startReq.summary.segments.get(0).length, "start seg 0 length");
            checkEq(0xF59E0BFF, startReq.summary.segments.get(0).colorRgba, "start seg 0 color");
            checkEq(30, startReq.summary.segments.get(1).length, "start seg 1 length");
            checkEq(0x1E293BFF, startReq.summary.segments.get(1).colorRgba, "start seg 1 color");

            // Verify C++ -> Java wire parity for LiveActivityUpdateRequest + updated segments.
            checkEq(1, NvWidgetsHost.updates.size(), "updateLiveActivity count");
            final WidgetTypes.LiveActivityUpdateRequest updReq = NvWidgetsHost.updates.get(0);
            checkEq("daytime:berlin", updReq.activityId, "update activityId");
            checkEq(2L, updReq.rev, "update rev");
            if (!Arrays.equals(new byte[] {0x40, 0x50}, updReq.stateBytes())) {
                throw new AssertionError("update stateBytes mismatch");
            }
            checkEq(null, updReq.staleDateEpochS, "update staleDateEpochS");
            checkEq(99.0, updReq.relevanceScore, "update relevanceScore");
            if (updReq.summary == null) throw new AssertionError("update summary must be non-null");
            checkEq("Sunset in 5 min", updReq.summary.subtitle, "update summary subtitle");
            checkEq("5m", updReq.summary.shortCriticalText, "update summary shortCriticalText");
            checkEq(0.92f, updReq.summary.progress, "update summary progress");
            checkEq(0xF97316FF, updReq.summary.accentRgba, "update summary accentRgba");
            checkEq(2, updReq.summary.segments.size(), "update segment count");
            checkEq(90, updReq.summary.segments.get(0).length, "update seg 0 length");
            checkEq(0xF97316FF, updReq.summary.segments.get(0).colorRgba, "update seg 0 color");
            checkEq(10, updReq.summary.segments.get(1).length, "update seg 1 length");
            checkEq(0x0F172AFF, updReq.summary.segments.get(1).colorRgba, "update seg 1 color");

            // Verify C++ -> Java wire parity for LiveActivityEndRequest.
            checkEq(1, NvWidgetsHost.ends.size(), "endLiveActivity count");
            final WidgetTypes.LiveActivityEndRequest endReq = NvWidgetsHost.ends.get(0);
            checkEq("daytime:berlin", endReq.activityId, "end activityId");
            checkEq(3L, endReq.finalRev, "end finalRev");
            if (!Arrays.equals(new byte[] {(byte) 0xFF}, endReq.finalStateBytes())) {
                throw new AssertionError("end finalStateBytes mismatch");
            }
            checkEq(WidgetTypes.LiveActivityDismissalPolicy.AFTER_DATE, endReq.dismissalPolicy, "end dismissalPolicy");
            checkEq(1700004000L, endReq.dismissAfterEpochS, "end dismissAfterEpochS");
            if (endReq.summary == null) throw new AssertionError("end summary must be non-null");
            checkEq("Sunset Complete", endReq.summary.title, "end summary title");
            checkEq("Night begins", endReq.summary.subtitle, "end summary subtitle");
            checkEq(1.0f, endReq.summary.progress, "end summary progress");
            checkEq(0, endReq.summary.segments.size(), "end summary segments empty");

            // Verify pushWidgetsChanged event emission through Host.cpp.
            NvWidgetsHost.nativeEmitWidgetsChanged();
            checkEq(1, nativeEmittedWidgetsChangedCount(), "emitted widgets_changed count");
        } finally {
            NvWidgetsHost.nativeUnregisterHost();
        }

        // 8. Verify zero leaked owned native buffers (and no double-frees/borrowed-frees occurred).
        checkEq(0, nativeLiveOwnedBufferCount(), "zero leaked owned buffers");
        System.out.println("WidgetsJniTest: ALL -Xcheck:jni CHECKS PASSED");
    }

    private static void checkEq(Object expected, Object actual, String label) {
        if (!java.util.Objects.equals(expected, actual)) {
            throw new AssertionError(label + ": expected=" + expected + ", actual=" + actual);
        }
    }
}
