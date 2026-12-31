package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import java.nio.ByteBuffer;
import java.util.concurrent.Executor;
import java.util.function.BooleanSupplier;
import java.util.function.Function;

/**
 * One runtime surface for a Java / Kotlin host: owns the {@link NativeRuntime} handle, the packed
 * scene arrays + {@link SceneReader}, a growable {@link EventRingWriter}, and wake
 * coalescing onto the owner thread.
 *
 * <p>Use it on its owner thread only (the thread that constructs it; Android: the main thread),
 * except {@link #isPaired} and its {@link #hostIngress} ({@link HostIngress}), which any thread
 * may call without racing {@link #close}. The wake
 * listener may fire on any thread; it posts at most one pending {@link #render} to
 * {@code ownerThread}.
 *
 * <p>{@link ByteBuffer} overloads require direct buffers ({@link ByteBuffer#isDirect()}) and read
 * slice {@code [0..length)} from byte offset {@code 0} (ignoring {@code position()}/{@code limit()},
 * validating {@code 0 <= length <= capacity()}). Heap {@code byte[]} overloads handle staging
 * automatically.
 *
 * <p>Frames &amp; re-entrancy: each new frame reaches the {@link FrameConsumer} while the scene is
 * acquired. Inside {@code onFrame} the reader and {@link #resource} bytes are valid; nothing may
 * touch the native scene afterwards (the reader and every pooled table reader are
 * {@link SceneReader#detach detached} before release). {@link #send} and {@link #scrollTo} made
 * inside {@code onFrame} (e.g. by listeners that fire while the consumer mutates its UI) are
 * deferred until right after the scene is released, and the frames they cause are delivered by the
 * same {@link #render} loop (bounded; the rest is posted), never by recursion. Structural calls
 * ({@link #attachApp}, {@link #setViewport}, {@link #setProps}, {@link #applyHotPatch},
 * {@link #measureSurface}, ...) are non-reentrant and throw {@link IllegalStateException} inside
 * {@code onFrame} or after {@link #close}, except {@code null}-clearing teardown calls
 * ({@link #setTextMeasurer}, {@link #setIntrinsicSizeInvalidatedListener},
 * {@link #setHostCallbackBridge}), which are idempotent no-ops once closed.
 */
public final class RuntimeSurface implements AutoCloseable, FrameHost {
    /** Receives each new frame while the scene is acquired. */
    public interface FrameConsumer {
        /** A host-only change requires another read of the current scene even if the tick is idle. */
        default boolean needsFrame() { return false; }
        void onFrame(SceneReader scene, RuntimeSurface surface);
        default void afterFrame(RuntimeSurface surface) {}
    }

    /** Receives raw {@code NV0V} v2 outbound batches drained from the attached app (read via {@link EventRingReader}). */
    public interface EmittedEventConsumer {
        void onEmittedEvents(byte[] nv0vBatch);
    }

    /** Zero-copy listener receiving outbound app events via a borrowed {@link EventRingReader} detached on return. */
    public interface EmittedEventReaderConsumer {
        void onEmittedEvents(EventRingReader reader);
    }

    static final int INITIAL_RING_BYTES = 64 * 1024;
    static final int MAX_RING_BYTES = 16 * 1024 * 1024;
    /** Frames one {@link #render} delivers back to back before posting the rest (UI fairness). */
    static final int MAX_FRAMES_PER_RENDER = 4;
    /** Upper bound of the {@code dt} passed to {@code tickEx} (matches core {@code MAX_DT_S = 0.1}). */
    static final float MAX_TICK_SECONDS = 0.1f;

    /** Initial compact JNI frame array table capacity; grows lazily if a surface publishes more tables. */
    static final int INITIAL_TABLE_CAPACITY = 16;

    private final SurfaceBuffers buffers;
    private final SurfaceRenderQueue renders;
    /** The thread that created the native surface: the only one allowed to free it. */
    private final Thread owner = Thread.currentThread();
    /** Guards {@link #handle} between {@link #close} and cross-thread safe runtime queries/ingress. */
    final Object handleLock = new Object();
    private final HostIngress hostIngress = new HostIngress(this);
    private final int[] out = new int[1];
    volatile long handle;
    private FrameConsumer consumer;
    private EmittedEventConsumer emittedEventConsumer;
    private EmittedEventReaderConsumer emittedEventReaderConsumer;
    /** Cached per app attach: skips per-frame JNI drain when no attached app exports `NV_IFACE_COMPONENT`. */
    private boolean emittedUnsupported = true;
    private final RenderLoop loop = new RenderLoop(this::deliverFrame, this::replayDeferred);
    private boolean inFrame;
    /** A {@link #render} loop is on the stack (a synchronous executor must not nest another). */
    private boolean rendering;
    /** Why the last acquired frame was rejected ({@link SceneException}), until one is delivered. */
    private String frameError;
    /** Events go to an {@code nv pair} server (answered asynchronously), not a local app. */
    private boolean paired;
    private NvTransport defaultTransport;

    /** @throws IllegalStateException when the runtime cannot create the surface */
    public RuntimeSurface(int surfaceId, float width, float height, float scaleFactor, Executor ownerThread) {
        this(surfaceId, width, height, scaleFactor, ownerThread, null);
    }

    /** @throws IllegalStateException when the runtime cannot create the surface */
    public RuntimeSurface(
            int surfaceId,
            float width,
            float height,
            float scaleFactor,
            Executor ownerThread,
            FrameScheduler frameScheduler) {
        this.handle = NativeRuntime.create(surfaceId, width, height, scaleFactor);
        if (handle == 0L) throw new IllegalStateException("nv runtime surface creation failed");
        this.renders = new SurfaceRenderQueue(ownerThread, frameScheduler, this::render);
        this.buffers = new SurfaceBuffers(surfaceId);
        NativeRuntime.setWakeListener(handle, renders::wake);
        this.defaultTransport = NvDefaultTransportFactory.create(handle, NativeRuntime.rawRuntimeHandle(handle));
        NvServiceRegistry.setDefaultTransport(this.defaultTransport);
    }

    /** Replaces ({@code null} clears) the platform {@link FrameScheduler}, canceling any prior pending tick. */
    public void setFrameScheduler(FrameScheduler scheduler) { renders.setScheduler(scheduler); }

    /** Call before removing the detached window's owner-thread callbacks. */
    public void pauseRendering() { renders.pause(); }

    /** Drain interrupted work after the new window's appearance and viewport are known. */
    public void resumeRendering() { if (handle != 0L) renders.resume(); }

    public long handle() { return handle; }

    /** Raw C-ABI {@code NvRuntimeHandle} pointer on the owner thread, or {@code 0L} when closed. */
    public long rawRuntimeHandle() { return handle == 0L ? 0L : NativeRuntime.rawRuntimeHandle(handle); }

    public void setFrameConsumer(FrameConsumer consumer) {
        this.consumer = consumer;
        loop.needsFrame = true;
    }

    /** Installs ({@code null} removes) the listener receiving outbound app events drained after ticks/dispatches. */
    public void setEmittedEventConsumer(EmittedEventConsumer listener) { this.emittedEventConsumer = listener; }

    /** Installs ({@code null} removes) a zero-copy listener receiving outbound app events via {@link EventRingReader}. */
    public void setEmittedEventReaderConsumer(EmittedEventReaderConsumer listener) { this.emittedEventReaderConsumer = listener; }

    /** The runtime's last error, else why the last frame was rejected, else {@code ""}. */
    public String lastError() {
        final long h = handle;
        if (h == 0L) return "";
        final String runtime = NativeRuntime.lastError(h);
        return runtime.isEmpty() && frameError != null ? frameError : runtime;
    }

    private void structural(String what) {
        if (inFrame) throw new IllegalStateException(what + " inside onFrame would invalidate the frame being read");
        if (handle == 0L) throw new IllegalStateException(what + " on a closed surface");
    }

    private int afterStructuralChange(int status) {
        if (status == NvRuntimeAbi.STATUS_OK) loop.needsFrame = true;
        return status;
    }

    private boolean isClosedClearing(Object nullableCallback) {
        return nullableCallback == null && !inFrame && handle == 0L;
    }

    /** Loads {@code soPath} ({@code nv_get_interface}) and attaches it, replacing any running app or pairing. */
    public int attachApp(String soPath, boolean carryState) {
        structural("attachApp");
        return source(NativeRuntime.attachApp(handle, soPath, carryState), false, true);
    }

    /** Resolves {@code symbolName} from {@code soPath} (or loaded process libraries when null/empty) and attaches it. */
    public int attachAppSymbol(String soPath, String symbolName, boolean carryState) {
        structural("attachAppSymbol");
        return source(NativeRuntime.attachAppSymbol(handle, soPath, symbolName, carryState), false, true);
    }

    public int detachApp() {
        structural("detachApp");
        return source(NativeRuntime.detachApp(handle), false, false);
    }

    /** Streams the scene from an {@code nv pair} server, replacing any local app. */
    public int pair(String uri, String token) {
        structural("pair");
        return source(NativeRuntime.pairConnect(handle, uri, token == null ? "" : token), true, false);
    }

    public int unpair() {
        structural("unpair");
        return source(NativeRuntime.pairDisconnect(handle), false, false);
    }

    /** A successful source switch: the next frame is due and dispatch follows the new source. */
    private int source(int status, boolean remote, boolean hasLocalApp) {
        if (status == NvRuntimeAbi.STATUS_OK) {
            paired = remote;
            emittedUnsupported = !hasLocalApp;
        }
        return afterStructuralChange(status);
    }

    @Override
    public boolean dispatchesSynchronously() {
        return !paired;
    }

    /** Cross-thread safe: never races {@link #close}. */
    public boolean isPaired() {
        synchronized (handleLock) {
            final long h = handle;
            return h != 0L && NativeRuntime.pairIsConnected(h);
        }
    }

    /**
     * Maps an Android {@code ComponentCallbacks2.TRIM_MEMORY_*} level to an
     * {@code NvAbi.MEMORY_PRESSURE_*} constant, or {@code 0} when below trim threshold.
     */
    public static int mapTrimMemoryLevel(int androidTrimLevel) {
        return SurfaceBuffers.mapTrimMemoryLevel(androidTrimLevel);
    }

    /** Cross-thread safe: broadcasts OS memory pressure without racing {@link #close}. */
    public int notifyMemoryPressure(int level) {
        return notifyMemoryPressure(level, null);
    }

    /**
     * Cross-thread safe: broadcasts OS memory pressure without racing {@link #close}, optionally
     * writing {@code [participantsNotified, bytesFreed, entriesEvicted]} into {@code outReport3}.
     */
    public int notifyMemoryPressure(int level, long[] outReport3) {
        synchronized (handleLock) {
            final long h = handle;
            return h == 0L
                    ? NvRuntimeAbi.STATUS_INVALID_ARG
                    : NativeRuntime.notifyMemoryPressure(h, level, outReport3);
        }
    }

    /** Applies a host-produced {@code NV02} frame (direct buffer {@code [0..length)}). */
    public int submitFrame(ByteBuffer nv02, int length) {
        structural("submitFrame");
        return afterStructuralChange(NativeRuntime.submitFrame(handle, nv02, length));
    }

    public int setViewport(float width, float height, float scaleFactor) {
        structural("setViewport");
        return afterStructuralChange(NativeRuntime.setViewport(handle, width, height, scaleFactor));
    }

    /** Installs ({@code null} removes; idempotent no-op when closed) the host text measurer; the next render relayouts. */
    public int setTextMeasurer(NativeRuntime.TextMeasurer measurer) {
        if (isClosedClearing(measurer)) return NvRuntimeAbi.STATUS_OK;
        structural("setTextMeasurer");
        return afterStructuralChange(NativeRuntime.setTextMeasurer(handle, measurer));
    }

    /**
     * Installs ({@code null} removes; idempotent no-op when closed) a host intrinsic leaf measurer
     * for {@code tableKey}; the next render relayouts.
     */
    public int setLeafMeasurer(Key64 tableKey, NativeRuntime.LeafMeasurer measurer) {
        if (tableKey == null) return NvRuntimeAbi.STATUS_INVALID_ARG;
        if (isClosedClearing(measurer)) return NvRuntimeAbi.STATUS_OK;
        structural("setLeafMeasurer");
        return afterStructuralChange(NativeRuntime.setLeafMeasurer(handle, tableKey.value(), measurer));
    }

    /**
     * Forwards embedding-host props encoded as a single {@link BinWriter} {@code NvBinValue} map
     * (direct buffer {@code [0..length)}). When {@code outChanged} is non-null with length {@code >= 1},
     * {@code outChanged[0]} receives whether the app reported a change.
     */
    private int finishChangedCall(int st, boolean[] outChanged) {
        final boolean changed = st == NvRuntimeAbi.STATUS_OK && out[0] != 0;
        if (outChanged != null && outChanged.length >= 1) outChanged[0] = changed;
        if (st == NvRuntimeAbi.STATUS_OK) {
            if (changed) loop.needsFrame = true;
            drainEmittedIfListening();
        }
        return st;
    }

    public int setProps(ByteBuffer binMap, int length, boolean[] outChanged) {
        structural("setProps");
        out[0] = 0;
        return finishChangedCall(NativeRuntime.setProps(handle, binMap, length, out), outChanged);
    }

    public int setProps(ByteBuffer binMap, int length) { return setProps(binMap, length, null); }
    public int setProps(byte[] binMap, boolean[] outChanged) {
        structural("setProps");
        return setProps(buffers.stageBytes(binMap), binMap == null ? 0 : binMap.length, outChanged);
    }
    public int setProps(byte[] binMap) { return setProps(binMap, null); }

    /** Manually drains outbound app events as an {@code NV0V} v2 byte array ({@code null} when empty or unsupported). */
    public byte[] drainEmittedEvents() { structural("drainEmittedEvents"); out[0] = NvRuntimeAbi.STATUS_OK; return NativeRuntime.drainEmittedEvents(handle, out); }
    /** Zero-copy drain of outbound app events directly into {@code reader}; returns {@code true} when non-empty. */
    public boolean drainEmittedEvents(EventRingReader reader) { structural("drainEmittedEvents"); return buffers.drainEmittedInto(handle, reader) == NvRuntimeAbi.STATUS_OK && reader.count() > 0; }
    /** Snapshots the attached app's state ({@code null} on error; see {@link #lastError}). */
    public byte[] snapshotState() { structural("snapshotState"); out[0] = NvRuntimeAbi.STATUS_OK; return NativeRuntime.snapshotState(handle, out); }
    /** Restores a state snapshot (direct buffer {@code [0..length)}) into the attached app. */
    public int restoreState(ByteBuffer state, int length) { structural("restoreState"); return afterStructuralChange(NativeRuntime.restoreState(handle, state, length)); }
    /** Restores a state snapshot into the attached app. */
    public int restoreState(byte[] state) { structural("restoreState"); return restoreState(buffers.stageBytes(state), state == null ? 0 : state.length); }
    public int saveStateFile(String path, int schemaVersion) { structural("saveStateFile"); return NativeRuntime.saveStateFile(handle, path, schemaVersion); }
    public int restoreStateFile(String path, int schemaVersion) { structural("restoreStateFile"); return afterStructuralChange(NativeRuntime.restoreStateFile(handle, path, schemaVersion)); }
    public int clearStateFile(String path) { structural("clearStateFile"); return NativeRuntime.clearStateFile(handle, path); }
    public int saveFrame0File(String path, long appBuildId, long envHash) { structural("saveFrame0File"); return NativeRuntime.saveFrame0File(handle, path, appBuildId, envHash); }
    public int bootFrame0File(String path, long appBuildId, long envHash) { structural("bootFrame0File"); return source(NativeRuntime.bootFrame0File(handle, path, appBuildId, envHash), false, false); }
    public int bootFrame0Bytes(ByteBuffer envelope, int length, long appBuildId, long envHash) { structural("bootFrame0Bytes"); return source(NativeRuntime.bootFrame0Bytes(handle, envelope, length, appBuildId, envHash), false, false); }
    public int bootFrame0Bytes(byte[] envelope, long appBuildId, long envHash) { structural("bootFrame0Bytes"); return bootFrame0Bytes(buffers.stageBytes(envelope), envelope == null ? 0 : envelope.length, appBuildId, envHash); }

    /** Applies a binary hot patch (direct buffer {@code [0..length)}); sets {@code needsFrame} when changed. */
    public int applyHotPatch(ByteBuffer patch, int length, boolean[] outChanged) { structural("applyHotPatch"); out[0] = 0; return finishChangedCall(NativeRuntime.applyHotPatch(handle, patch, length, out), outChanged); }
    public int applyHotPatch(ByteBuffer patch, int length) { return applyHotPatch(patch, length, null); }
    public int applyHotPatch(byte[] patch, boolean[] outChanged) { structural("applyHotPatch"); return applyHotPatch(buffers.stageBytes(patch), patch == null ? 0 : patch.length, outChanged); }
    public int applyHotPatch(byte[] patch) { return applyHotPatch(patch, null); }

    /** Measures the surface into caller-owned {@code outMeasure[0..4)} ({@code [w, h, firstBaseline, lastBaseline]}). */
    public int measureSurface(
            float minWidth, float minHeight, float maxWidth, float maxHeight, int flags, float[] outMeasure) {
        structural("measureSurface");
        return NativeRuntime.measureSurface(handle, minWidth, minHeight, maxWidth, maxHeight, flags, outMeasure);
    }

    /** Measures the surface, returning {@code null} on failure (see {@link #lastError}). */
    public SurfaceMeasure measureSurface(
            float minWidth, float minHeight, float maxWidth, float maxHeight, int flags) {
        structural("measureSurface");
        return buffers.measureSurface(handle, minWidth, minHeight, maxWidth, maxHeight, flags);
    }

    /** Installs ({@code null} removes; idempotent no-op when closed) the intrinsic-size invalidation callback. */
    public int setIntrinsicSizeInvalidatedListener(Runnable listener) {
        if (isClosedClearing(listener)) return NvRuntimeAbi.STATUS_OK;
        structural("setIntrinsicSizeInvalidatedListener");
        return NativeRuntime.setIntrinsicSizeInvalidatedListener(handle, listener);
    }

    /** The cross-thread host ingress (callable from any thread, never racing {@link #close}). */
    public HostIngress hostIngress() {
        return hostIngress;
    }

    /** Installs ({@code null} removes; idempotent no-op when closed) the {@code NV_IFACE_HOST = 5} callback bridge. */
    public int setHostCallbackBridge(NativeRuntime.HostCallbackBridge bridge) {
        if (isClosedClearing(bridge)) return NvRuntimeAbi.STATUS_OK;
        structural("setHostCallbackBridge");
        return NativeRuntime.setHostCallbackBridge(handle, bridge);
    }

    private void drainEmittedIfListening() {
        final EmittedEventReaderConsumer readerListener = emittedEventReaderConsumer;
        final EmittedEventConsumer listener = emittedEventConsumer;
        if ((readerListener == null && listener == null) || emittedUnsupported || handle == 0L || inFrame || loop.closeAfterFrame) return;
        if (readerListener != null && listener == null) {
            if (buffers.drainEmittedToListener(handle, readerListener) == NvRuntimeAbi.STATUS_UNSUPPORTED) emittedUnsupported = true;
            return;
        }
        out[0] = NvRuntimeAbi.STATUS_OK;
        final byte[] batch = NativeRuntime.drainEmittedEvents(handle, out);
        if (out[0] == NvRuntimeAbi.STATUS_UNSUPPORTED) { emittedUnsupported = true; return; }
        if (batch != null && batch.length > 0) {
            if (listener != null) listener.onEmittedEvents(batch);
            if (readerListener != null) readerListener.onEmittedEvents(new EventRingReader().attach(batch));
        }
    }

    @Override
    public int send(EventWriter writer) {
        return sendInternal(writer, false, null);
    }

    @Override
    public int sendEx(EventWriter writer, int[] outDisposition) {
        SurfaceBuffers.resetDisposition(outDisposition);
        if (writer == null) return NvRuntimeAbi.STATUS_INVALID_ARG;
        final int st = sendInternal(writer, true, outDisposition);
        SurfaceBuffers.splitDispositionWord(outDisposition);
        return st;
    }

    @Override public boolean handlesRawPointer() { return handle != 0L; }

    @Override public int setGestureSettings(float ts, float md, int lp, int dt, float mf) {
        return handle == 0L ? NvRuntimeAbi.STATUS_INVALID_ARG
                : NativeRuntime.setGestureSettings(handle, ts, md, lp, dt, mf, 0);
    }

    @Override public int setReducedMotion(boolean reduced) {
        return handle == 0L ? NvRuntimeAbi.STATUS_INVALID_ARG : NativeRuntime.setReducedMotion(handle, reduced);
    }

    private int sendInternal(EventWriter writer, boolean useEx, int[] outDisposition) {
        if (handle == 0L) return NvRuntimeAbi.STATUS_INVALID_ARG;
        final boolean defer = inFrame || rendering;
        final int writeSt = buffers.writeEventBatch(writer, defer, () -> dispatchPending(false, null));
        if (writeSt != NvRuntimeAbi.STATUS_OK) return writeSt;
        if (defer) return NvRuntimeAbi.STATUS_OK;
        final int st = dispatchPending(useEx, outDisposition);
        if (loop.needsFrame) render();
        return st;
    }

    private int dispatchPending() {
        return dispatchPending(false, null);
    }

    /** Dispatches and clears the pending ring; a changed app schedules a frame ({@code needsFrame}). */
    private int dispatchPending(boolean useEx, int[] outDisposition) {
        if (buffers.ring().count() == 0) return NvRuntimeAbi.STATUS_OK;
        out[0] = 0;
        // Guard against a synchronous wake re-entering `render()`/`dispatchPending()` before
        // `ring.reset()` (e.g. inline Direct-FFI async completions on a synchronous executor).
        final boolean wasRendering = rendering;
        rendering = true;
        final int st;
        try {
            st = buffers.dispatchRing(handle, useEx, out, outDisposition);
        } finally {
            rendering = wasRendering;
        }
        if (st == NvRuntimeAbi.STATUS_OK) {
            if (out[0] != 0) loop.needsFrame = true;
            drainEmittedIfListening();
        }
        return st;
    }

    /** Deepest painted raw {@code NodeId} at {@code (x, y)} (the press hit), or {@link #PRESS_HIT_UNKNOWN} (inside a frame, failed, closed). */
    @Override
    public long pressHit(float x, float y) {
        if (handle == 0L || inFrame) return PRESS_HIT_UNKNOWN;
        out[0] = 0;
        return NativeRuntime.hitTestPainted(handle, x, y, out) == NvRuntimeAbi.STATUS_OK
                ? Integer.toUnsignedLong(out[0])
                : PRESS_HIT_UNKNOWN;
    }

    @Override
    public int focusTraverse(
            int currentFocused, int direction, int flags, int[] outTarget, int[] outFlags) {
        if (handle == 0L) return NvRuntimeAbi.STATUS_INVALID_ARG;
        if (inFrame) return NvRuntimeAbi.STATUS_BUSY;
        final int[] flagsBuf = outFlags != null && outFlags.length > 0 ? outFlags : out;
        flagsBuf[0] = 0;
        final int st = NativeRuntime.focusTraverse(handle, currentFocused, direction, flags, outTarget, flagsBuf);
        if (st == NvRuntimeAbi.STATUS_OK
                && (flagsBuf[0] & NvRuntimeAbi.FOCUS_TRAVERSE_OUT_SCROLLED) != 0) {
            loop.needsFrame = true;
        }
        return st;
    }

    /** Syncs the runtime's scroll offset of {@code nodeId} (hit testing, app scroll state); deferred inside {@code onFrame} / {@code render}. */
    @Override public int scrollTo(int nodeId, float x, float y) {
        return handle == 0L ? NvRuntimeAbi.STATUS_INVALID_ARG : buffers.scrollTo(handle, inFrame || rendering, nodeId, x, y);
    }

    @Override public boolean hasScrolledTo(int nodeId, float x, float y) { return buffers.hasScrolledTo(nodeId, x, y); }

    /**
     * Ticks the runtime and hands each changed frame to the consumer, then applies what the
     * consumer deferred (scrolls, events) and delivers the frames those cause, up to
     * {@link #MAX_FRAMES_PER_RENDER} (the rest is posted to the owner thread). Returns {@code true}
     * when a frame was delivered. Inside {@code onFrame} / {@code afterFrame} it only schedules a
     * render. A {@link #close} requested inside {@code render} runs when the loop ends, also when
     * the consumer throws (the exception then propagates).
     */
    public boolean render() {
        if (handle == 0L) return false;
        if (inFrame || rendering) {
            loop.needsFrame = true;
            loop.retryAfterIdle = renders.deferNestedRender();
            return false;
        }
        rendering = true;
        try {
            return loop.run(renders);
        } finally {
            rendering = false;
            if (loop.closeAfterFrame) close();
        }
    }

    /** Bounded owner-thread turns. A delivered frame and a tick with only emitted events share the queue. */
    static final class RenderLoop {
        private final BooleanSupplier deliverFrame, replayDeferred;
        boolean needsFrame = true;
        boolean closeAfterFrame;
        // An inline owner can run its wake inside an idle tick, leaving no posted callback.
        boolean retryAfterIdle;

        RenderLoop(BooleanSupplier deliverFrame, BooleanSupplier replayDeferred) {
            this.deliverFrame = deliverFrame;
            this.replayDeferred = replayDeferred;
        }

        boolean run(SurfaceRenderQueue renders) {
            boolean delivered = false;
            for (int frames = 0; frames < MAX_FRAMES_PER_RENDER; frames++) {
                if (!renders.beginRender()) return delivered;
                retryAfterIdle = false;
                final boolean frame = deliverFrame.getAsBoolean();
                delivered |= frame;
                if (closeAfterFrame) return delivered;
                // Both paths drain emitted events. Replay after listeners release their borrowed
                // batch, even without a frame. A missing consumer can leave needsFrame set forever.
                final boolean more = replayDeferred.getAsBoolean();
                final boolean requested = frame ? needsFrame : retryAfterIdle;
                if (closeAfterFrame || !(more || requested)) return delivered;
            }
            renders.wake();
            return delivered;
        }
    }

    /**
     * One tick + (when changed) one acquired frame handed to the consumer. A frame the reader
     * rejects (malformed, e.g. from a broken pairing server) is skipped, not thrown at the host:
     * {@link #lastError} says why, and the next published frame is read as a gap.
     */
    private boolean deliverFrame() {
        final int changed = buffers.tickAndSchedule(handle, renders);
        if (changed < 0) return false;
        if (consumer == null || (changed == 0 && !loop.needsFrame && !consumer.needsFrame())) {
            drainEmittedIfListening();
            return false;
        }
        if (buffers.acquireScene(handle) != NvRuntimeAbi.STATUS_OK) {
            return false;
        }
        inFrame = true;
        boolean ok = false;
        try {
            loop.needsFrame = false;  // retrying a rejected frame would fail the same way
            try {
                buffers.reader().attach(buffers.header(), buffers.slabs());
            } catch (SceneException e) {
                frameError = "rejected a malformed frame: " + e.getMessage();
                return false;
            }
            frameError = null;
            consumer.onFrame(buffers.reader(), this);
            ok = true;
        } finally {
            buffers.detachAndReleaseScene(handle);
            inFrame = false;
        }
        if (ok && handle != 0L && !loop.closeAfterFrame) consumer.afterFrame(this);
        drainEmittedIfListening();
        return ok;
    }

    /** Non-negative milliseconds elapsed since {@code originNanos} (safe for negative/wrapped {@code System.nanoTime}). */
    public static long elapsedMs(long originNanos, long nowNanos) { return SurfaceBuffers.elapsedMs(originNanos, nowNanos); }

    /** Clamps elapsed nanoseconds to {@code [0, MAX_TICK_SECONDS]}. */
    public static float clampTickSeconds(long deltaNanos) { return SurfaceBuffers.clampTickSeconds(deltaNanos); }

    /** Applies one {@code tickEx} demand outcome to {@code scheduler}. */
    public static void dispatchTickDemand(int demand, int nextTickMs, FrameScheduler scheduler, Runnable task) {
        dispatchTickDemand(demand, nextTickMs, scheduler, task, null);
    }

    /** Applies one {@code tickEx} demand outcome, falling back to {@code fallbackWake} when {@code scheduler} is null. */
    public static void dispatchTickDemand(
            int demand, int nextTickMs, FrameScheduler scheduler, Runnable task, Runnable fallbackWake) {
        if (scheduler == null) {
            if (demand == NvRuntimeAbi.TICK_DEMAND_NEXT_FRAME && fallbackWake != null) fallbackWake.run();
            return;
        }
        if (demand == NvRuntimeAbi.TICK_DEMAND_NEXT_FRAME) scheduler.postNextFrame(task);
        else if (demand == NvRuntimeAbi.TICK_DEMAND_AFTER_MS) scheduler.postDelayed(task, Math.max(1L, Integer.toUnsignedLong(nextTickMs)));
        else scheduler.cancel();
    }

    /** A reply can change the scene or emit another batch whose listener sends again. */
    private boolean replayDeferred() {
        final boolean scrolled = buffers.replayDeferredScrolls(handle);
        if (buffers.ring().count() == 0) return scrolled;
        dispatchPending();
        return scrolled || buffers.ring().count() != 0 || (consumer != null && loop.needsFrame);
    }

    /**
     * Bytes of resource {@code id} in the frame being consumed (a private duplicate: callers may
     * move its position freely), or {@code null} outside {@code onFrame} / for dead ids; the kind
     * lands in {@link #resourceKind}.
     */
    @Override public ByteBuffer resource(int id) { return buffers.resource(handle, inFrame, id); }
    @Override public Key64 resourceKind() { return buffers.resourceKind(); }

    @Override public <T> T readScene(Function<SceneReader, T> read) {
        if (handle == 0L || inFrame) return null;
        inFrame = true;
        try { return buffers.readScene(handle, read); } finally { inFrame = false; }
    }

    /**
     * Destroys the surface (after the current frame when called inside {@code onFrame}).
     * Idempotent: closing a closed surface does nothing.
     *
     * @throws IllegalStateException off the thread that created the surface (before touching any
     *     owner-thread state: a frame may be in flight there); the surface stays open
     */
    @Override
    public void close() {
        if (handle == 0L) return;
        if (Thread.currentThread() != owner) {
            throw new IllegalStateException("close must run on the surface's owner thread (" + owner.getName() + ")");
        }
        if (inFrame || rendering) {
            loop.closeAfterFrame = true;
            return;
        }
        loop.closeAfterFrame = false;
        final long h = handle;
        // Clear and drain cross-thread callbacks BEFORE acquiring `handleLock`: in-flight
        // callbacks may call `completeHostRequest`/`pushHostEvent`/`publishHostChannel`/`isPaired`
        // (which synchronize on `handleLock`), so draining outside the lock prevents AB-BA
        // deadlock against `NativeRuntime.destroy`. Only the owner thread can install callbacks
        // or close, so no new callback can start once cleared here.
        renders.pause();
        buffers.reader().resetValidationCache();
        final NvTransport tx = defaultTransport;
        defaultTransport = null;
        if (tx != null) {
            NvServiceRegistry.clearDefaultTransportIf(tx);
            if (tx instanceof AutoCloseable) {
                try {
                    ((AutoCloseable) tx).close();
                } catch (Exception ignored) {
                }
            }
        }
        NativeRuntime.setWakeListener(h, null);
        NativeRuntime.setIntrinsicSizeInvalidatedListener(h, null);
        NativeRuntime.setHostCallbackBridge(h, null);
        emittedUnsupported = true;
        synchronized (handleLock) {
            if (handle == 0L) return;
            final int st = NativeRuntime.destroy(handle);
            if (st != NvRuntimeAbi.STATUS_OK) {
                throw new IllegalStateException("close refused (status " + st + "): it must run on the surface's owner thread");
            }
            handle = 0L;
        }
    }
}
