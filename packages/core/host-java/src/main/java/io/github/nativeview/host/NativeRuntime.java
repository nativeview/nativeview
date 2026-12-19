package io.github.nativeview.host;

import java.nio.ByteBuffer;

/**
 * JNI binding of {@code libnv_runtime}'s {@code NvRuntimeApi} for Java / Kotlin hosts (Android
 * View hosts, Jetpack Compose, desktop JVM suites). Implemented by the shared JNI library
 * ({@code packages/core/host-java/jni}: {@code libnv_android_shell}); load it before the first call.
 *
 * <p>A {@code long} handle is one runtime surface. All calls except {@link #pairIsConnected},
 * {@link #notifyMemoryPressure}, {@link #completeHostRequest}, {@link #pushHostEvent}, and
 * {@link #publishHostChannel} must run on
 * the thread that called {@link #create} (the runtime's owner thread; {@link #destroy} from another
 * thread is refused and leaks the surface rather than freeing it under its owner). Cross-thread
 * calls must not race {@link #destroy} of the same handle ({@link RuntimeSurface} serializes them).
 * Every {@code int} result is an {@code NvRuntimeAbi.STATUS_*} code (never negative); values come
 * back through caller-owned out arrays so they never collide with statuses (node ids are raw
 * unsigned {@code u32} bits). {@link #lastError} explains failures.
 *
 * <p>Scene lifetime: {@link #acquireScene} fills a packed frame for
 * {@link SceneReader#attach(long[], ByteBuffer[])}; its direct buffers (and those of
 * {@link #resource}) stay valid only until {@link #releaseScene} or any other call on the handle,
 * which releases the scene first so the runtime can write again.
 *
 * <p>{@link ByteBuffer} arguments MUST be direct ({@link ByteBuffer#isDirect()}); heap buffers
 * fail with {@code STATUS_INVALID_ARG}. Native JNI always reads byte slice {@code [0..length)}
 * from the buffer's base address (ignoring {@code position()} and {@code limit()}, validating
 * {@code 0 <= length <= capacity()}). Except for {@link #submitFrame}, {@code (null, 0)} or a
 * 0-capacity direct buffer with {@code length == 0} is accepted as an empty slice.
 *
 * <p>Re-entrancy: owner-thread callbacks ({@link TextMeasurer}, {@link HostCallbackBridge}) run
 * synchronously while the runtime holds internal state locks and MUST NOT re-enter owner-thread
 * mutating JNI entry points on the same handle (cross-thread safe methods such as
 * {@link #completeHostRequest}, {@link #pushHostEvent}, {@link #publishHostChannel}, and
 * {@link #pairIsConnected} remain safe).
 */
public final class NativeRuntime {
    private NativeRuntime() {}

    /** Host text / paragraph measurer installed with {@link #setTextMeasurer}; called during layout and hit-testing. */
    @FunctionalInterface
    public interface TextMeasurer {
        /**
         * Writes the size of {@code text} at {@code fontSize} logical points and CSS
         * {@code fontWeight} to {@code out[0..2)}: unconstrained when {@code maxWidth} is
         * {@code +Infinity}, the min-content size when it is not a positive number, otherwise
         * wrapped at {@code maxWidth}. Non-finite or negative sizes count as 0.
         */
        void measure(String text, float fontSize, int fontWeight, float maxWidth, float[] out);

        /**
         * Measures attributed paragraph {@code p} into {@code out[0..2)} (unconstrained when
         * {@code maxWidth} is {@code +Infinity}, min-content when it is not a positive number).
         * The default measures the text at its largest run size.
         */
        default void measureParagraph(ParagraphRuns p, float maxWidth, float[] out) {
            float maxSize = p.size() > 0 ? p.fontSizes[0] : SceneSemantics.DEFAULT_FONT_SIZE;
            final int weight = p.size() > 0 ? p.fontWeights[0] : SceneSemantics.DEFAULT_FONT_WEIGHT;
            for (int i = 1; i < p.size(); i++) {
                if (p.fontSizes[i] > maxSize) maxSize = p.fontSizes[i];
            }
            measure(p.text, maxSize, weight, maxWidth, out);
        }

        /**
         * Hit-tests paragraph {@code p} at paragraph-local {@code (x, y)} inside {@code boxWidth}.
         * Returns the owning run's {@code p.nodeIds[i]}, or {@code 0} on miss / trailing
         * whitespace / {@code HIDDEN} run.
         */
        default int hitTestParagraph(ParagraphRuns p, float boxWidth, float x, float y) {
            return 0;
        }

        /**
         * Zero-copy direct-buffer paragraph measurement entry point invoked by JNI.
         *
         * <p>{@code p} is detached immediately on return; implementations caching layouts must take
         * {@link ParagraphView#snapshot()}. Defaults to {@link #measureParagraph} for compatibility
         * with simple/test measurers.
         */
        default void measureParagraphView(ParagraphView p, float maxWidth, float[] out) {
            measureParagraph(p.toParagraphRuns(), maxWidth, out);
        }

        /**
         * Zero-copy direct-buffer paragraph hit-test entry point invoked by JNI.
         * Defaults to {@link #hitTestParagraph} for compatibility with simple/test measurers.
         */
        default int hitTestParagraphView(ParagraphView p, float boxWidth, float x, float y) {
            return hitTestParagraph(p.toParagraphRuns(), boxWidth, x, y);
        }
    }

    /**
     * Thin raw callback bridge for {@code NV_IFACE_HOST = 5} installed with
     * {@link #setHostCallbackBridge}. Methods return an {@link HybridRuntime.HostStatus} code
     * ({@code 0} = OK, {@code 1} = PENDING, negative = error).
     */
    public interface HostCallbackBridge {
        /**
         * Handles a raw capability invocation. For synchronous {@code OK} replies, store the
         * reply bytes in {@code outPayload[0]} (leave {@code null} for an empty reply). For
         * {@code PENDING}, complete later from any thread via {@link #completeHostRequest}.
         */
        int invoke(int serviceId, int methodId, long requestId, byte[] request, byte[][] outPayload);

        /** Handles an outbound channel publish from the app. */
        int publishChannel(int channelId, int flags, byte[] payload);
    }

    /**
     * Zero-copy direct-buffer {@code NV_IFACE_HOST = 5} callback bridge installed with
     * {@link #setHostCallbackBridge}. Borrowed {@link ByteBuffer} views are valid only for the
     * synchronous callback duration; write {@code OK} replies directly into {@code outBuf} and
     * store the written (or required, for {@code BUFFER_TOO_SMALL}) byte count in {@code outLen[0]}.
     */
    public interface HostDirectCallbackBridge extends HostCallbackBridge {
        int invokeDirect(
                int serviceId, int methodId, long requestId,
                ByteBuffer request, ByteBuffer outBuf, int[] outLen);

        int publishChannelDirect(int channelId, int flags, ByteBuffer payload);

        @Override
        default int invoke(int serviceId, int methodId, long requestId, byte[] request, byte[][] outPayload) {
            throw new UnsupportedOperationException("HostDirectCallbackBridge uses invokeDirect");
        }

        @Override
        default int publishChannel(int channelId, int flags, byte[] payload) {
            throw new UnsupportedOperationException("HostDirectCallbackBridge uses publishChannelDirect");
        }
    }

    /** Asynchronous completion callback for {@link #invokeHostServiceAsync}. */
    @FunctionalInterface
    public interface HostInvokeCompletion {
        void onComplete(long requestId, int hostStatus, byte[] payload);
    }

    /** Zero-copy direct-buffer asynchronous completion callback (borrowed {@code ByteBuffer} valid during callback). */
    @FunctionalInterface
    public interface HostInvokeDirectCompletion {
        void onComplete(long requestId, int hostStatus, ByteBuffer payload);
    }

    /** Observer callback for {@link #setHostEventCallback}. */
    @FunctionalInterface
    public interface HostEventListener {
        void onEvent(int serviceId, int eventId, int flags, byte[] payload);
    }

    /** Zero-copy direct-buffer observer callback (borrowed {@code ByteBuffer} valid during callback). */
    @FunctionalInterface
    public interface HostDirectEventListener {
        void onEvent(int serviceId, int eventId, int flags, ByteBuffer payload);
    }

    /**
     * Host intrinsic leaf-measurement callback installed per table key with {@link #setLeafMeasurer}.
     * Called synchronously on the owner thread during runtime Taffy layout; writes content-box
     * {@code [widthDp, heightDp]} into {@code outWh} and returns {@code true} when this measurer
     * supplies intrinsic sizing for the leaf.
     */
    @FunctionalInterface
    public interface LeafMeasurer {
        boolean measure(
                int nodeId,
                int flags,
                float knownWidth,
                float knownHeight,
                float availWidth,
                float availHeight,
                int availWidthKind,
                int availHeightKind,
                float paddingX,
                float paddingY,
                float borderWidth,
                float aspectRatio,
                float fontSize,
                int fontWeight,
                int[] rowWords,
                ByteBuffer textSlab,
                float[] outWh);
    }

    /**
     * New surface. On failure throws {@link IllegalStateException} with the runtime's reason
     * (missing / mismatched {@code NvRuntimeApi}, or the runtime's last error).
     */
    public static native long create(int surfaceId, float width, float height, float scaleFactor);

    /**
     * Releases the scene, clears callbacks, detaches the app, and frees the surface; refused
     * ({@code STATUS_INVALID_ARG}, the surface stays alive) off the owner thread.
     */
    public static native int destroy(long handle);

    /** Last failure message of this handle ({@code ""} when none). */
    public static native String lastError(long handle);

    /**
     * Loads the app module at {@code soPath} through the runtime's {@code load_app_module} (a
     * private staged copy on desktop, in place on Android / iOS) and attaches it, replacing the
     * running app or pairing; the previous module unloads after its app is destroyed.
     * {@code carryState} restores the running app's {@code NV_IFACE_DEV} state into the new app.
     * A failure ({@code STATUS_IO}, {@code STATUS_NOT_FOUND}, {@code STATUS_UNSUPPORTED}) keeps the
     * running app.
     */
    public static native int attachApp(long handle, String soPath, boolean carryState);

    /**
     * Resolves {@code symbolName} ({@code null} / empty defaults to {@code "nv_get_interface"})
     * from {@code soPath} ({@code null} / empty searches already-loaded process libraries) and
     * attaches it, replacing any running app or pairing.
     */
    public static native int attachAppSymbol(long handle, String soPath, String symbolName, boolean carryState);

    public static native int detachApp(long handle);

    /** Raw C-ABI {@code NvRuntimeHandle} pointer for cross-library attachment ({@code 0L} when closed or off-thread). */
    public static native long rawRuntimeHandle(long handle);

    /** Applies the first {@code length} bytes of {@code nv02} (an {@code NV02} frame, direct buffer). */
    public static native int submitFrame(long handle, ByteBuffer nv02, int length);

    public static native int setViewport(long handle, float width, float height, float scaleFactor);

    /** Renders / drains pending work; {@code outChanged[0]} is 1 when the scene changed. */
    public static native int tick(long handle, float dtSeconds, int[] outChanged);

    /**
     * Advances one frame at monotonic {@code nowMs} via {@code tick_ex}; writes
     * {@code [changed, demand, nextTickMs]} into {@code outOutcome3} (nullable, length &gt;= 3).
     * {@code nextTickMs} is clamped to {@link Integer#MAX_VALUE} (`INT32_MAX`) to avoid signed
     * {@code int} wraparound across JNI.
     */
    public static native int tickEx(long handle, float dtSeconds, long nowMs, int[] outOutcome3);

    /**
     * Dispatches the first {@code length} bytes of an {@link EventRingWriter} {@code NV0V} v2
     * frame (direct buffer); {@code outChanged[0]} is 1 when the app changed.
     */
    public static native int dispatchEvents(long handle, ByteBuffer ring, int length, int[] outChanged);

    /**
     * Dispatches an {@code NV0V} v2 frame via {@code dispatch_events_ex}; writes changed flag to
     * {@code outChanged[0]} and {@code NvRuntimeAbi.INPUT_DISPOSITION_*} to
     * {@code outDisposition[0]} (both nullable).
     */
    public static native int dispatchEventsEx(
            long handle, ByteBuffer ring, int length, int[] outChanged, int[] outDisposition);

    /**
     * Byte offset in {@code [0, alignment)} advancing direct {@code buf}'s base address to a
     * multiple of power-of-two {@code alignment}, or {@code -1} if invalid / non-direct.
     */
    public static native int directBufferAlignOffset(ByteBuffer buf, int alignment);

    /**
     * Zero-copy split-slab event dispatch: reads {@code eventCount} contiguous 64-byte
     * {@code NvEvent}s at {@code eventsBuf[eventsOffset..)} (borrowing in place with zero copies
     * when 64-byte aligned and handles are canonical) and arena bytes at {@code arenaBuf[0..arenaLen)}.
     */
    public static native int dispatchEventSlabs(
            long handle, ByteBuffer eventsBuf, int eventsOffset, int eventCount,
            ByteBuffer arenaBuf, int arenaLen, int[] outChanged);

    /** Zero-copy split-slab variant of {@link #dispatchEventsEx}. */
    public static native int dispatchEventSlabsEx(
            long handle, ByteBuffer eventsBuf, int eventsOffset, int eventCount,
            ByteBuffer arenaBuf, int arenaLen, int[] outChanged, int[] outDisposition);

    /** Installs live OS gesture settings (`0` keeps `GESTURE_POLICY` defaults). */
    public static native int setGestureSettings(
            long handle, float touchSlopDp, float mouseDragSlopPx, int longPressMs,
            int doubleTapMs, float minFlingDpS, int maxPointers);

    /** Forwards live OS `prefers-reduced-motion` (`true` = reduce). */
    public static native int setReducedMotion(long handle, boolean reduced);

    /** Deepest painted raw {@code NodeId} at {@code (x, y)} logical points into {@code outNodeId[0]} ({@code 0} = none). */
    public static native int hitTestPainted(long handle, float x, float y, int[] outNodeId);

    /**
     * Queries the surface's installed {@code FocusTraversalPolicy} in {@code direction}
     * ({@code NvRuntimeAbi.FOCUS_DIR_*}) from {@code currentFocused} ({@code 0}: unfocused),
     * writing the resolved raw {@code NodeId} to {@code outTarget[0]} and
     * {@code NvRuntimeAbi.FOCUS_TRAVERSE_OUT_*} bits to {@code outFlags[0]} (if non-null).
     */
    public static native int focusTraverse(
            long handle, int currentFocused, int direction, int flags, int[] outTarget, int[] outFlags);

    /** Scrolls {@code nodeId} by {@code (dx, dy)}; writes the clamped offset to {@code outXY} when non-null. */
    public static native int scrollBy(long handle, int nodeId, float dx, float dy, float[] outXY);

    /**
     * Acquires the published scene into {@code header} (length {@code >= NvJniFrame.headerLen(tableCount)},
     * up to {@code NvJniFrame.HEADER_LEN}) and {@code slabs} (length {@code >= NvJniFrame.slabsLen(tableCount)},
     * up to {@code NvJniFrame.SLABS_LEN}). When arrays are at least {@code H_TABLES}/{@code S_TABLES}
     * but too short for the active table count, writes the required count into {@code header[H_TABLE_COUNT]}
     * and returns {@code STATUS_INVALID_ARG}.
     */
    public static native int acquireScene(long handle, long[] header, ByteBuffer[] slabs);

    public static native void releaseScene(long handle);

    /**
     * Canonical bytes of resource {@code resourceId} in the acquired scene (an empty buffer for an
     * empty payload), or {@code null} when it is not live or no scene is held; {@code outKind[0]}
     * receives the resource kind key.
     */
    public static native ByteBuffer resource(long handle, int resourceId, long[] outKind);

    /** Installs ({@code null} removes) the host text measurer; the next tick relayouts. */
    public static native int setTextMeasurer(long handle, TextMeasurer measurer);

    /**
     * Installs ({@code null} removes) an intrinsic leaf measurer for nodes carrying {@code tableKey};
     * the next tick relayouts.
     */
    public static native int setLeafMeasurer(long handle, long tableKey, LeafMeasurer measurer);

    /**
     * Installs ({@code null} removes) the wake listener: {@code run()} is called on ANY thread when
     * frames or pairing work are ready; it must only post a {@link #tick} to the owner thread.
     */
    public static native int setWakeListener(long handle, Runnable listener);

    /**
     * Connects to an {@code nv pair} server ({@code ws://host:port/...}, or TLS with
     * {@code cert_sha256}), replacing a running local app; an invalid URI keeps it running.
     */
    public static native int pairConnect(long handle, String uri, String token);

    public static native int pairDisconnect(long handle);

    /** Cross-thread safe. */
    public static native boolean pairIsConnected(long handle);

    /**
     * Cross-thread safe: broadcasts OS memory pressure ({@code NvAbi.MEMORY_PRESSURE_*}) to this
     * surface's {@code MemoryPressureHub}. When {@code outReport3} is non-null (length {@code >= 3}),
     * writes {@code [participantsNotified, bytesFreed, entriesEvicted]}.
     */
    public static native int notifyMemoryPressure(long handle, int level, long[] outReport3);

    /** Cross-thread safe shorthand without a trim report. */
    public static int notifyMemoryPressure(long handle, int level) {
        return notifyMemoryPressure(handle, level, null);
    }

    /**
     * Forwards embedding-host props encoded as a single {@link BinWriter} {@code NvBinValue}
     * {@code Map} in the first {@code length} bytes of {@code binMap} (direct buffer; {@code length == 0}
     * sends an empty prop map); {@code outChanged[0]} is 1 when the app changed.
     */
    public static native int setProps(long handle, ByteBuffer binMap, int length, int[] outChanged);

    /**
     * Drains app-emitted events encoded as an {@code NV0V} v2 frame readable by
     * {@link EventRingReader}, or {@code null} when empty or on error; {@code outStatus[0]}
     * receives the {@code STATUS_*} code when non-null.
     */
    public static native byte[] drainEmittedEvents(long handle, int[] outStatus);

    /**
     * Zero-copy direct-buffer variant of {@link #drainEmittedEvents}: populates {@code outSlabs2}
     * with cached native {@code [eventsBuf, arenaBuf]} views (valid until the next runtime call on
     * {@code handle}) and {@code outCounts3} with {@code [status, eventCount, arenaLen]}.
     */
    public static native int drainEmittedEventsDirect(long handle, ByteBuffer[] outSlabs2, int[] outCounts3);

    /**
     * Snapshots the attached app's {@code NV_IFACE_DEV} state, or {@code null} on error;
     * {@code outStatus[0]} receives the {@code STATUS_*} code when non-null.
     */
    public static native byte[] snapshotState(long handle, int[] outStatus);

    /** Restores the first {@code length} bytes of {@code state} (direct buffer) into the app. */
    public static native int restoreState(long handle, ByteBuffer state, int length);

    /** Persists the app state snapshot as a crash-atomic checksummed {@code StateFile}. */
    public static native int saveStateFile(long handle, String path, int schemaVersion);

    /** Restores a {@code StateFile} written by {@link #saveStateFile}. */
    public static native int restoreStateFile(long handle, String path, int schemaVersion);

    /** Deletes a {@code StateFile} (cold start; {@code STATUS_OK} when already absent). */
    public static native int clearStateFile(long handle, String path);

    /** Atomically writes the active scene as a checksummed Frame-0 {@code frame0.nv02} file. */
    public static native int saveFrame0File(long handle, String path, long appBuildId, long envHash);

    /** Validates and boots a persisted Frame-0 {@code frame0.nv02} file into the replica scene. */
    public static native int bootFrame0File(long handle, String path, long appBuildId, long envHash);

    /** Validates and boots the first {@code length} bytes of an in-memory Frame-0 envelope (direct buffer). */
    public static native int bootFrame0Bytes(long handle, ByteBuffer envelope, int length, long appBuildId, long envHash);

    /** Applies the first {@code length} bytes of a binary hot patch (direct buffer); {@code outChanged[0]} is 1 when applied. */
    public static native int applyHotPatch(long handle, ByteBuffer patch, int length, int[] outChanged);

    /**
     * Measures the surface under constraints and {@code NvRuntimeAbi.MEASURE_FLAG_*} bits; writes
     * {@code [width, height, firstBaseline, lastBaseline]} (NaN baselines = absent) to {@code outMeasure[0..4)}.
     */
    public static native int measureSurface(
            long handle, float minWidth, float minHeight, float maxWidth, float maxHeight, int flags, float[] outMeasure);

    /** Installs ({@code null} removes and drains) the intrinsic-size invalidation callback. */
    public static native int setIntrinsicSizeInvalidatedListener(long handle, Runnable listener);

    /** Installs ({@code null} removes and drains) the {@code NV_IFACE_HOST = 5} callback bridge. */
    public static native int setHostCallbackBridge(long handle, HostCallbackBridge bridge);

    /**
     * Completes a {@code PENDING} host request from ANY thread and triggers wake (direct buffer
     * {@code [0..length)}).
     */
    public static native int completeHostRequest(
            long handle, long requestId, int hostStatus, ByteBuffer payload, int length);

    /** Completes a {@code PENDING} host request from ANY thread using a heap {@code byte[]} ({@code null} = empty). */
    public static native int completeHostRequest(long handle, long requestId, int hostStatus, byte[] payload);

    /**
     * Enqueues an unsolicited host push event from ANY thread and triggers wake (direct buffer
     * {@code [0..length)}).
     */
    public static native int pushHostEvent(long handle, int serviceId, int eventId, ByteBuffer payload, int length);

    /** Enqueues an unsolicited host push event from ANY thread using a heap {@code byte[]} ({@code null} = empty). */
    public static native int pushHostEvent(long handle, int serviceId, int eventId, byte[] payload);

    /**
     * Enqueues an inbound host channel message from ANY thread and triggers wake (direct buffer
     * {@code [0..length)}).
     */
    public static native int publishHostChannel(long handle, int channelId, int flags, ByteBuffer payload, int length);

    /** Enqueues an inbound host channel message from ANY thread using a heap {@code byte[]} ({@code null} = empty). */
    public static native int publishHostChannel(long handle, int channelId, int flags, byte[] payload);

    /**
     * Reads the active attached app's Direct-FFI {@code (surface_id, reload_gen)} token into
     * {@code outToken[0..2)} ({@code [0, 0]} when no app is attached).
     */
    public static native int directSurfaceToken(long handle, int[] outToken);

    /**
     * Emits a Direct-FFI typed push event into {@code DirectEventHub} from ANY thread
     * ({@code surfaceId == 0} broadcasts; {@code payload == null} emits empty payload).
     */
    public static native int directEventEmit(
            long handle, int surfaceId, int reloadGen, int serviceId, int eventId, int flags, byte[] payload);

    /** Zero-copy direct-buffer variant of {@link #directEventEmit} ({@code [0..length)}). */
    public static native int directEventEmit(
            long handle, int surfaceId, int reloadGen, int serviceId, int eventId, int flags,
            ByteBuffer payload, int length);

    /** Function pointer ({@code NvDirectRegisterOpsFn}) registering Direct-FFI host ops tables. */
    public static native long registerHostOpsPtr();

    /** Function pointer ({@code NvDirectUnregisterOpsFn}) unregistering Direct-FFI host ops tables. */
    public static native long unregisterHostOpsPtr();

    /** Function pointer ({@code NvDirectRegisterWireBridgeFn}) registering Direct-FFI wire bridges for {@code nv pair}. */
    public static native long registerWireBridgePtr();

    /** Function pointer ({@code NvDirectEventSinkFn}) emitting Direct-FFI push events. */
    public static native long directEventEmitPtr();

    /**
     * Packed Direct-FFI surface token {@code (surfaceId & 0xFFFF_FFFFL) | ((reloadGen & 0xFFFF_FFFFL) << 32)},
     * or {@code 0L} when detached / invalid.
     */
    public static native long directSurfaceTokenPacked(long handle);

    /**
     * Synchronously invokes a host/runtime service from the host side through
     * {@code NvRuntimeApi::invoke_host_service}. Returns an {@link HybridRuntime.HostStatus} code;
     * on {@code OK}, {@code outReply[0]} receives the reply bytes.
     */
    public static native int invokeHostService(
            long handle, long ownerTag, int serviceId, int methodId, byte[] request, byte[][] outReply);

    /**
     * Zero-copy direct-buffer variant of {@link #invokeHostService}. Writes required/actual byte
     * count into {@code outLen[0]} and returns the raw {@code NvHostStatus}.
     */
    public static native int invokeHostServiceDirect(
            long handle,
            long ownerTag,
            int serviceId,
            int methodId,
            ByteBuffer request,
            int reqLen,
            ByteBuffer outBuf,
            int outCap,
            int[] outLen);

    /**
     * Invokes a host/runtime service asynchronously; on {@code PENDING}, writes the live request
     * ID into {@code outRequestId[0]} and invokes {@code completion} once on completion or cancel.
     */
    public static native int invokeHostServiceAsync(
            long handle,
            long ownerTag,
            int serviceId,
            int methodId,
            byte[] request,
            byte[][] outReply,
            long[] outRequestId,
            HostInvokeCompletion completion);

    /**
     * Zero-copy direct-buffer asynchronous invocation path. On {@code OK}, writes byte count into
     * {@code outLen[0]} and reply bytes into {@code outBuf}; on {@code PENDING}, writes request ID
     * into {@code outRequestId[0]} and invokes {@code completion} once with a borrowed direct
     * {@code ByteBuffer} view over Rust's owned reply buffer.
     */
    public static native int invokeHostServiceAsyncDirect(
            long handle,
            long ownerTag,
            int serviceId,
            int methodId,
            ByteBuffer request,
            int reqLen,
            ByteBuffer outBuf,
            int outCap,
            int[] outLen,
            long[] outRequestId,
            HostInvokeDirectCompletion completion);

    /**
     * Cancels a single host-side request ({@code requestId != 0}, matching {@code ownerTag}) or
     * every in-flight request for {@code ownerTag} ({@code requestId == 0, ownerTag != 0}).
     */
    public static native int cancelHostRequest(long handle, long ownerTag, long requestId);

    /** Installs ({@code null} clears and drains) a host-side event observer callback. */
    public static native int setHostEventCallback(long handle, HostEventListener listener);

    /** Installs ({@code null} clears and drains) a zero-copy direct-buffer host event observer. */
    public static native int setHostDirectEventCallback(long handle, HostDirectEventListener listener);

}
