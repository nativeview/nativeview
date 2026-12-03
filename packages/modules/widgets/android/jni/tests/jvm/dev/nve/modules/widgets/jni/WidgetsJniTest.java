package dev.nve.modules.widgets.jni;

import dev.nve.host.SceneReader;
import dev.nve.host.TableReader;
import dev.nve.host.generated.NveJniFrame;
import dev.nve.modules.widgets.generated.NveWidgetsTables;
import dev.nve.host.generated.NveRuntimeAbi;
import dev.nve.host.generated.NveTables;
import dev.nve.modules.widgets.NveWidgetsNativeBridge;
import dev.nve.modules.widgets.WidgetTypes;
import dev.nve.modules.widgets.WidgetWireCodec;
import java.nio.ByteBuffer;
import java.util.Arrays;
import java.util.List;

/**
 * Live JVM {@code -Xcheck:jni} verification of {@code NveWidgetsJni.cpp} + {@code JniFramePacker}
 * against {@code mock_widgets_provider.cpp}.
 */
public final class WidgetsJniTest {
    private static native int nativeLiveOwnedBufferCount();

    public static void main(String[] args) {
        System.loadLibrary("nve_widgets_jni_test");

        // 1. configureContainer
        checkEq(NveRuntimeAbi.STATUS_OK, NveWidgetsNativeBridge.nativeConfigureContainer("/tmp/nve-widgets-test"),
                "configureContainer valid");
        checkEq(NveRuntimeAbi.STATUS_INVALID_ARG, NveWidgetsNativeBridge.nativeConfigureContainer(""),
                "configureContainer empty");
        checkEq(NveRuntimeAbi.STATUS_INVALID_ARG, NveWidgetsNativeBridge.nativeConfigureContainer(null),
                "configureContainer null");

        // 2. getTimeline
        final int[] status = new int[1];
        final byte[] metaBytes = NveWidgetsNativeBridge.nativeGetTimeline(
                "todos", WidgetTypes.WidgetFamily.SYSTEM_MEDIUM, new byte[0], status);
        checkEq(NveRuntimeAbi.STATUS_OK, status[0], "getTimeline status");
        final WidgetTypes.WidgetTimelineMeta meta = WidgetWireCodec.decodeTimelineMeta(metaBytes);
        checkEq(2, meta.entries.size(), "timeline entry count");
        checkEq(1700000000L, meta.entries.get(0).effectiveEpochS, "entry 0 epoch");
        checkEq(WidgetTypes.WidgetReloadPolicy.Kind.AFTER_EPOCH_S, meta.reloadPolicy.kind, "reload policy kind");
        checkEq(1700001200L, meta.reloadPolicy.afterEpochS, "reload policy afterEpochS");

        // 3. listConfigOptions
        final byte[] optsAllBytes = NveWidgetsNativeBridge.nativeListConfigOptions("todos", null, status);
        checkEq(NveRuntimeAbi.STATUS_OK, status[0], "listConfigOptions all");
        final List<WidgetTypes.WidgetConfigOption> optsAll = WidgetWireCodec.decodeConfigOptions(optsAllBytes);
        checkEq(2, optsAll.size(), "all options count");
        checkEq("inbox", optsAll.get(0).id, "opt 0 id");
        checkEq("Active sprint", optsAll.get(1).subtitle, "opt 1 subtitle");

        final byte[] optsWorkBytes = NveWidgetsNativeBridge.nativeListConfigOptions("todos", "work", status);
        checkEq(NveRuntimeAbi.STATUS_OK, status[0], "listConfigOptions filtered");
        checkEq(1, WidgetWireCodec.decodeConfigOptions(optsWorkBytes).size(), "filtered options count");

        // 4. dispatchAction (PerformHttp) + completeHttpAction
        final WidgetTypes.WidgetActionRequest req = new WidgetTypes.WidgetActionRequest(
                0x1122334455667788L, 0x8877665544332211L, new byte[] {1, 2}, Boolean.TRUE, 100L);
        final byte[] dispBytes = NveWidgetsNativeBridge.nativeDispatchAction(
                WidgetWireCodec.encodeActionRequest(req), status);
        checkEq(NveRuntimeAbi.STATUS_OK, status[0], "dispatchAction status");
        final WidgetTypes.WidgetActionResult disp = WidgetWireCodec.decodeActionResult(dispBytes);
        checkEq(WidgetTypes.WidgetActionResult.Kind.PERFORM_HTTP, disp.kind, "dispatch result kind");
        checkEq("POST", disp.method, "http method");
        checkEq("/rpc/complete", disp.path, "http path");
        checkEq(true, disp.reloadOptimistic, "reload optimistic");

        final WidgetTypes.HttpActionCompletion completion = new WidgetTypes.HttpActionCompletion(
                disp.opId, disp.reloadKind, 200, WidgetTypes.HttpCompletionErrorKind.NONE, new byte[0]);
        final byte[] doneBytes = NveWidgetsNativeBridge.nativeCompleteHttpAction(
                WidgetWireCodec.encodeHttpActionCompletion(completion), status);
        checkEq(NveRuntimeAbi.STATUS_OK, status[0], "completeHttpAction status");
        final WidgetTypes.WidgetActionResult done = WidgetWireCodec.decodeActionResult(doneBytes);
        checkEq(WidgetTypes.WidgetActionResult.Kind.COMPLETED, done.kind, "complete kind");
        checkEq("todos", done.reloadKind, "complete reloadKind");

        // 5. Scoped batchBegin -> batchRender (2 entries reusing JniFramePacker) -> batchResourcePayload -> batchEnd
        final long batch = NveWidgetsNativeBridge.nativeBatchBegin(
                "todos", WidgetTypes.WidgetFamily.SYSTEM_MEDIUM, new byte[0], status);
        checkEq(NveRuntimeAbi.STATUS_OK, status[0], "batchBegin status");
        if (batch == 0L) throw new AssertionError("expected non-zero batch handle");

        final long[] header = new long[NveJniFrame.HEADER_LEN];
        final ByteBuffer[] slabs = new ByteBuffer[NveJniFrame.SLABS_LEN];
        final SceneReader reader = new SceneReader();
        try {
            for (int frame = 1; frame <= 2; frame++) {
                final int rc = NveWidgetsNativeBridge.nativeBatchRender(
                        batch, 1700000000L + frame * 60L, new byte[] {(byte) frame}, header, slabs);
                checkEq(NveRuntimeAbi.STATUS_OK, rc, "batchRender status frame " + frame);
                reader.attach(header, slabs);
                checkEq((long) frame, reader.frameId(), "monotonic frameId");
                checkEq(3, reader.nodeCapacity(), "nodeCapacity");

                final TableReader textTable = reader.findTable(NveTables.Text.KEY);
                final int tRow = reader.rowOf(textTable, 2);
                checkEq("Hello JNI Widget", reader.text(textTable, tRow, NveTables.Text.TEXT), "text content");

                final TableReader styleTable = reader.findTable(NveWidgetsTables.WidgetStyle.KEY);
                final int sRow = reader.rowOf(styleTable, 2);
                checkEq(WidgetTypes.WIDGET_STYLE_ACCENTABLE,
                        styleTable.u32(sRow, NveWidgetsTables.WidgetStyle.STYLE_FLAGS), "widget style flags");

                final TableReader actionTable = reader.findTable(NveWidgetsTables.WidgetAction.KEY);
                final int aRow = reader.rowOf(actionTable, 2);
                checkEq(0x1122334455667788L, actionTable.u64(aRow, NveWidgetsTables.WidgetAction.ACTION_ID), "action id");
                checkEq("/items/42", reader.text(actionTable, aRow, NveWidgetsTables.WidgetAction.ROUTE), "action route");
                final int resId = actionTable.u32(aRow, NveWidgetsTables.WidgetAction.PAYLOAD);
                checkEq(7, resId, "payload res id");

                // Borrowed resource payload copy (must NEVER trigger nve_widget_free_buffer!)
                final long[] outKind = new long[1];
                final byte[] rawRes = NveWidgetsNativeBridge.nativeBatchResourcePayload(batch, resId, outKind, status);
                checkEq(NveRuntimeAbi.STATUS_OK, status[0], "batchResourcePayload status");
                checkEq(NveWidgetsTables.WidgetAction.PAYLOAD_RESOURCE_KIND.value(), outKind[0], "payload resource kind");
                final byte[] payload = WidgetWireCodec.decodeCanonicalActionPayload(rawRes);
                final byte[] expectedPayload = new byte[] {(byte) 0xAA, (byte) 0xBB, (byte) 0xCC, (byte) 0xDD, (byte) 0xEE};
                if (!Arrays.equals(expectedPayload, payload)) {
                    throw new AssertionError("payload mismatch: " + Arrays.toString(payload));
                }

                // Missing resource id returns NOT_FOUND cleanly
                final byte[] missing = NveWidgetsNativeBridge.nativeBatchResourcePayload(batch, 999, outKind, status);
                checkEq(NveRuntimeAbi.STATUS_NOT_FOUND, status[0], "missing resource status");
                if (missing != null) throw new AssertionError("expected null for missing resource");

                reader.detach();
            }
        } finally {
            reader.detach();
            NveWidgetsNativeBridge.nativeBatchEnd(batch);
        }

        // 6. Wrong-thread batch access, invalid handles, embedded-NUL strings, and packer recovery under -Xcheck:jni.
        checkEq(NveRuntimeAbi.STATUS_INVALID_ARG, NveWidgetsNativeBridge.nativeConfigureContainer("bad\0dir"),
                "configureContainer embedded NUL");
        final long batch2 = NveWidgetsNativeBridge.nativeBatchBegin(
                "todos", WidgetTypes.WidgetFamily.SYSTEM_SMALL, new byte[0], status);
        checkEq(NveRuntimeAbi.STATUS_OK, status[0], "batch2 begin");
        try {
            // Non-owner thread must be rejected cleanly without corrupting batch2.
            final int[] wrongThreadRc = new int[1];
            final Thread other = new Thread(() -> {
                wrongThreadRc[0] = NveWidgetsNativeBridge.nativeBatchRender(
                        batch2, 1700000000L, new byte[0], new long[NveJniFrame.HEADER_LEN], new ByteBuffer[NveJniFrame.SLABS_LEN]);
                NveWidgetsNativeBridge.nativeBatchEnd(batch2); // must NOT destroy owner's batch
            });
            other.start();
            try {
                other.join();
            } catch (InterruptedException e) {
                throw new AssertionError(e);
            }
            checkEq(NveRuntimeAbi.STATUS_INVALID_ARG, wrongThreadRc[0], "wrong-thread batchRender rejected");

            // Short slabs array triggers failure; subsequent valid render on owner thread recovers cleanly!
            checkEq(NveRuntimeAbi.STATUS_INVALID_ARG,
                    NveWidgetsNativeBridge.nativeBatchRender(batch2, 1700000000L, new byte[0], header, new ByteBuffer[1]),
                    "short slabs rejected");
            checkEq(NveRuntimeAbi.STATUS_OK,
                    NveWidgetsNativeBridge.nativeBatchRender(batch2, 1700000000L, new byte[0], header, slabs),
                    "owner thread recovers after failure");
        } finally {
            NveWidgetsNativeBridge.nativeBatchEnd(batch2);
        }
        // Closed handle rejected cleanly.
        checkEq(NveRuntimeAbi.STATUS_INVALID_ARG,
                NveWidgetsNativeBridge.nativeBatchRender(batch2, 1700000000L, new byte[0], header, slabs),
                "closed batch handle rejected");

        // 7. Verify zero leaked owned native buffers (and no double-frees/borrowed-frees occurred).
        checkEq(0, nativeLiveOwnedBufferCount(), "zero leaked owned buffers");
        System.out.println("WidgetsJniTest: ALL -Xcheck:jni CHECKS PASSED");
    }

    private static void checkEq(Object expected, Object actual, String label) {
        if (!java.util.Objects.equals(expected, actual)) {
            throw new AssertionError(label + ": expected=" + expected + ", actual=" + actual);
        }
    }
}
