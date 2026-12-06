package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvJniFrame;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import java.nio.BufferOverflowException;
import java.nio.ByteBuffer;
import java.util.Arrays;
import java.util.concurrent.Executor;
import java.util.concurrent.atomic.AtomicBoolean;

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
 * {@link SceneReader#detach detached} before release). {@link #send} and {@link #scrollBy} made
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
        void onFrame(SceneReader scene, RuntimeSurface surface);
    }

    /** Receives raw {@code NV0V} v2 outbound batches drained from the attached app (read via {@link EventRingReader}). */
    public interface EmittedEventConsumer {
        void onEmittedEvents(byte[] nv0vBatch);
    }

    static final int INITIAL_RING_BYTES = 64 * 1024;
    static final int MAX_RING_BYTES = 16 * 1024 * 1024;
    /** Frames one {@link #render} delivers back to back before posting the rest (UI fairness). */
    static final int MAX_FRAMES_PER_RENDER = 4;
    /** Upper bound of the {@code dt} passed to {@code tickEx} (matches core {@code MAX_DT_S = 0.1}). */
    static final float MAX_TICK_SECONDS = 0.1f;

    /** Initial compact JNI frame array table capacity; grows lazily if a surface publishes more tables. */
    static final int INITIAL_TABLE_CAPACITY = 16;

    private long[] header = new long[NvJniFrame.headerLen(INITIAL_TABLE_CAPACITY)];
    private ByteBuffer[] slabs = new ByteBuffer[NvJniFrame.slabsLen(INITIAL_TABLE_CAPACITY)];
    private final SceneReader reader = new SceneReader();
    private final int surfaceId;
    private final Executor ownerThread;
    /** The thread that created the native surface: the only one allowed to free it. */
    private final Thread owner = Thread.currentThread();
    private final AtomicBoolean renderPosted = new AtomicBoolean();
    /** Guards {@link #handle} between {@link #close} and cross-thread safe runtime queries/ingress. */
    final Object handleLock = new Object();
    private final HostIngress hostIngress = new HostIngress(this);
    private final int[] out = new int[1];
    private final int[] tickOut = new int[3];
    private final long[] kind = new long[1];
    private final float[] scrollOut = new float[2];
    private final float[] measureOut = new float[4];
    private EventRingWriter ring;
    private final DirectScratch scratch = new DirectScratch();
    volatile long handle;
    private FrameConsumer consumer;
    private EmittedEventConsumer emittedEventConsumer;
    /** Cached per app attach: skips per-frame JNI drain when no attached app exports `NV_IFACE_COMPONENT`. */
    private boolean emittedUnsupported = true;
    private boolean needsFrame = true;
    private boolean inFrame;
    private boolean closeAfterFrame;
    /** A {@link #render} loop is on the stack (a synchronous executor must not nest another). */
    private boolean rendering;
    /** Why the last acquired frame was rejected ({@link SceneException}), until one is delivered. */
    private String frameError;
    /** Events go to an {@code nv pair} server (answered asynchronously), not a local app. */
    private boolean paired;
    private final long clockOriginNanos = System.nanoTime();
    private long lastTickNanos;
    private boolean hasLastTick;
    private FrameScheduler frameScheduler;
    private final Runnable scheduledTickTask = this::onScheduledTick;
    private final Runnable wakeFallbackTask = this::onWake;
    // Scrolls made inside `onFrame`, replayed after release (typed: node ids are raw u32 bits).
    private int[] deferredScrollIds = new int[4];
    private float[] deferredScrollDeltas = new float[8];
    private int deferredScrolls;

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
        this.surfaceId = surfaceId;
        this.ownerThread = ownerThread;
        this.frameScheduler = frameScheduler;
        this.ring = new EventRingWriter(ByteBuffer.allocateDirect(INITIAL_RING_BYTES), surfaceId);
        NativeRuntime.setWakeListener(handle, this::onWake);
    }

    /** Replaces ({@code null} clears) the platform {@link FrameScheduler}, canceling any prior pending tick. */
    public void setFrameScheduler(FrameScheduler scheduler) {
        if (this.frameScheduler != null) this.frameScheduler.cancel();
        this.frameScheduler = scheduler;
    }

    /** Cancels any pending scheduled frame or delayed tick (e.g. when a host view detaches). */
    public void cancelPendingTicks() {
        if (frameScheduler != null) frameScheduler.cancel();
    }

    public long handle() {
        return handle;
    }

    public void setFrameConsumer(FrameConsumer consumer) {
        this.consumer = consumer;
        needsFrame = true;
    }

    /**
     * Installs ({@code null} removes) the listener receiving outbound app events drained after
     * every tick, event dispatch, prop update, and hot patch.
     */
    public void setEmittedEventConsumer(EmittedEventConsumer listener) {
        this.emittedEventConsumer = listener;
    }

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
        if (status == NvRuntimeAbi.STATUS_OK) needsFrame = true;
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
        if (androidTrimLevel >= 80 || androidTrimLevel == 15) {
            return NvAbi.MEMORY_PRESSURE_CRITICAL;
        }
        if (androidTrimLevel >= 20) {
            return NvAbi.MEMORY_PRESSURE_BACKGROUND;
        }
        if (androidTrimLevel >= 5) {
            return NvAbi.MEMORY_PRESSURE_MODERATE;
        }
        return 0;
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
     * Forwards embedding-host props encoded as a single {@link BinWriter} {@code NvBinValue} map
     * (direct buffer {@code [0..length)}). When {@code outChanged} is non-null with length {@code >= 1},
     * {@code outChanged[0]} receives whether the app reported a change.
     */
    public int setProps(ByteBuffer binMap, int length, boolean[] outChanged) {
        structural("setProps");
        out[0] = 0;
        final int st = NativeRuntime.setProps(handle, binMap, length, out);
        final boolean changed = st == NvRuntimeAbi.STATUS_OK && out[0] != 0;
        if (outChanged != null && outChanged.length >= 1) outChanged[0] = changed;
        if (st == NvRuntimeAbi.STATUS_OK) {
            if (changed) needsFrame = true;
            drainEmittedIfListening();
        }
        return st;
    }

    public int setProps(ByteBuffer binMap, int length) { return setProps(binMap, length, null); }

    public int setProps(byte[] binMap, boolean[] outChanged) {
        structural("setProps");
        final int len = binMap == null ? 0 : binMap.length;
        return setProps(scratch.of(binMap), len, outChanged);
    }

    public int setProps(byte[] binMap) { return setProps(binMap, null); }

    /** Manually drains outbound app events as an {@code NV0V} v2 byte array ({@code null} when empty or unsupported). */
    public byte[] drainEmittedEvents() {
        structural("drainEmittedEvents");
        out[0] = NvRuntimeAbi.STATUS_OK;
        return NativeRuntime.drainEmittedEvents(handle, out);
    }

    /** Snapshots the attached app's state ({@code null} on error; see {@link #lastError}). */
    public byte[] snapshotState() {
        structural("snapshotState");
        out[0] = NvRuntimeAbi.STATUS_OK;
        return NativeRuntime.snapshotState(handle, out);
    }

    /** Restores a state snapshot (direct buffer {@code [0..length)}) into the attached app. */
    public int restoreState(ByteBuffer state, int length) {
        structural("restoreState");
        return afterStructuralChange(NativeRuntime.restoreState(handle, state, length));
    }

    /** Restores a state snapshot into the attached app. */
    public int restoreState(byte[] state) {
        structural("restoreState");
        final int len = state == null ? 0 : state.length;
        return restoreState(scratch.of(state), len);
    }

    public int saveStateFile(String path, int schemaVersion) {
        structural("saveStateFile");
        return NativeRuntime.saveStateFile(handle, path, schemaVersion);
    }

    public int restoreStateFile(String path, int schemaVersion) {
        structural("restoreStateFile");
        return afterStructuralChange(NativeRuntime.restoreStateFile(handle, path, schemaVersion));
    }

    public int clearStateFile(String path) {
        structural("clearStateFile");
        return NativeRuntime.clearStateFile(handle, path);
    }

    public int saveFrame0File(String path, long appBuildId, long envHash) {
        structural("saveFrame0File");
        return NativeRuntime.saveFrame0File(handle, path, appBuildId, envHash);
    }

    public int bootFrame0File(String path, long appBuildId, long envHash) {
        structural("bootFrame0File");
        return source(NativeRuntime.bootFrame0File(handle, path, appBuildId, envHash), false, false);
    }

    public int bootFrame0Bytes(ByteBuffer envelope, int length, long appBuildId, long envHash) {
        structural("bootFrame0Bytes");
        return source(NativeRuntime.bootFrame0Bytes(handle, envelope, length, appBuildId, envHash), false, false);
    }

    public int bootFrame0Bytes(byte[] envelope, long appBuildId, long envHash) {
        structural("bootFrame0Bytes");
        final int len = envelope == null ? 0 : envelope.length;
        return bootFrame0Bytes(scratch.of(envelope), len, appBuildId, envHash);
    }

    /**
     * Applies a binary hot patch (direct buffer {@code [0..length)}); sets {@code needsFrame} when
     * changed and writes {@code outChanged[0]} when non-null.
     */
    public int applyHotPatch(ByteBuffer patch, int length, boolean[] outChanged) {
        structural("applyHotPatch");
        out[0] = 0;
        final int st = NativeRuntime.applyHotPatch(handle, patch, length, out);
        final boolean changed = st == NvRuntimeAbi.STATUS_OK && out[0] != 0;
        if (outChanged != null && outChanged.length >= 1) outChanged[0] = changed;
        if (st == NvRuntimeAbi.STATUS_OK) {
            if (changed) needsFrame = true;
            drainEmittedIfListening();
        }
        return st;
    }

    /** Applies a binary hot patch (direct buffer {@code [0..length)}); sets {@code needsFrame} when changed. */
    public int applyHotPatch(ByteBuffer patch, int length) {
        return applyHotPatch(patch, length, null);
    }

    /** Applies a binary hot patch; sets {@code needsFrame} when changed and writes {@code outChanged[0]} when non-null. */
    public int applyHotPatch(byte[] patch, boolean[] outChanged) {
        structural("applyHotPatch");
        final int len = patch == null ? 0 : patch.length;
        return applyHotPatch(scratch.of(patch), len, outChanged);
    }

    /** Applies a binary hot patch; sets {@code needsFrame} when changed. */
    public int applyHotPatch(byte[] patch) {
        return applyHotPatch(patch, null);
    }

    /** Measures the surface into caller-owned {@code outMeasure[0..4)} ({@code [w, h, firstBaseline, lastBaseline]}). */
    public int measureSurface(
            float minWidth, float minHeight, float maxWidth, float maxHeight, int flags, float[] outMeasure) {
        structural("measureSurface");
        return NativeRuntime.measureSurface(handle, minWidth, minHeight, maxWidth, maxHeight, flags, outMeasure);
    }

    /** Measures the surface, returning {@code null} on failure (see {@link #lastError}). */
    public SurfaceMeasure measureSurface(
            float minWidth, float minHeight, float maxWidth, float maxHeight, int flags) {
        if (measureSurface(minWidth, minHeight, maxWidth, maxHeight, flags, measureOut) != NvRuntimeAbi.STATUS_OK) {
            return null;
        }
        return new SurfaceMeasure(measureOut[0], measureOut[1], measureOut[2], measureOut[3]);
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
        final EmittedEventConsumer listener = emittedEventConsumer;
        if (listener == null || emittedUnsupported || handle == 0L || inFrame || closeAfterFrame) return;
        out[0] = NvRuntimeAbi.STATUS_OK;
        final byte[] batch = NativeRuntime.drainEmittedEvents(handle, out);
        if (out[0] == NvRuntimeAbi.STATUS_UNSUPPORTED) {
            emittedUnsupported = true;
            return;
        }
        if (batch != null && batch.length > 0) listener.onEmittedEvents(batch);
    }

    /**
     * Writes events with {@code writer} and dispatches them (rendering when the app changed), or,
     * inside {@code onFrame}, right after the frame is released. A batch that does not fit flushes
     * the pending events and grows the ring (up to 16 MiB). Returns a {@code STATUS_*} code.
     */
    @Override
    public int send(EventWriter writer) {
        return sendInternal(writer, false, null);
    }

    @Override
    public int sendEx(EventWriter writer, int[] outDisposition) {
        if (outDisposition != null && outDisposition.length > 0) {
            outDisposition[0] = NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH;
            if (outDisposition.length > 1) outDisposition[1] = 0;
        }
        if (writer == null) return NvRuntimeAbi.STATUS_INVALID_ARG;
        final int st = sendInternal(writer, true, outDisposition);
        if (outDisposition != null && outDisposition.length > 0) {
            // The C ABI word carries the disposition in its low byte and `POINTER_OUTCOME_*` above it.
            final int word = outDisposition[0];
            outDisposition[0] = word & NvRuntimeAbi.INPUT_DISPOSITION_MASK;
            if (outDisposition.length > 1) outDisposition[1] = word & ~NvRuntimeAbi.INPUT_DISPOSITION_MASK;
        }
        return st;
    }

    private int sendInternal(EventWriter writer, boolean useEx, int[] outDisposition) {
        if (handle == 0L) return NvRuntimeAbi.STATUS_INVALID_ARG;
        final int count = ring.count();
        final int arenaLength = ring.arenaLength();
        try {
            writer.write(ring);
        } catch (BufferOverflowException e) {
            ring.truncate(count, arenaLength);  // the batch is all-or-nothing
            final int st = inFrame || count == 0 ? NvRuntimeAbi.STATUS_OK : dispatchPending(false, null);
            if (st != NvRuntimeAbi.STATUS_OK) return st;
            if (!growAndRetry(writer)) return NvRuntimeAbi.STATUS_INVALID_ARG;
        } catch (RuntimeException e) {
            ring.truncate(count, arenaLength);
            throw e;
        }
        if (inFrame) return NvRuntimeAbi.STATUS_OK;
        final int st = dispatchPending(useEx, outDisposition);
        if (needsFrame) render();
        return st;
    }

    private boolean growAndRetry(EventWriter writer) {
        for (int cap = ring.capacity() * 2; cap <= MAX_RING_BYTES; cap *= 2) {
            final EventRingWriter grown = ring.copyTo(ByteBuffer.allocateDirect(cap));
            final int count = grown.count();
            final int arenaLength = grown.arenaLength();
            try {
                writer.write(grown);
                ring = grown;
                return true;
            } catch (BufferOverflowException retry) {
                grown.truncate(count, arenaLength);  // still too small: double again
            }
        }
        return false;
    }

    private int dispatchPending() {
        return dispatchPending(false, null);
    }

    /** Dispatches and clears the pending ring; a changed app schedules a frame ({@code needsFrame}). */
    private int dispatchPending(boolean useEx, int[] outDisposition) {
        if (ring.count() == 0) return NvRuntimeAbi.STATUS_OK;
        out[0] = 0;
        // Guard against synchronous `onWake()` re-entering `render()`/`dispatchPending()` before
        // `ring.reset()` (e.g. inline Direct-FFI async completions on a synchronous executor).
        final boolean wasRendering = rendering;
        rendering = true;
        final int st;
        try {
            st = useEx
                    ? NativeRuntime.dispatchEventsEx(
                            handle, ring.buffer(), ring.length(), out, outDisposition)
                    : NativeRuntime.dispatchEvents(handle, ring.buffer(), ring.length(), out);
        } finally {
            ring.reset();
            rendering = wasRendering;
        }
        if (st == NvRuntimeAbi.STATUS_OK) {
            if (out[0] != 0) needsFrame = true;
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
            needsFrame = true;
        }
        return st;
    }

    /** Syncs the runtime's scroll offset of {@code nodeId} (hit testing, app scroll state); deferred inside {@code onFrame}. */
    @Override
    public int scrollBy(int nodeId, float dx, float dy) {
        if (handle == 0L) return NvRuntimeAbi.STATUS_INVALID_ARG;
        if (!inFrame) return NativeRuntime.scrollBy(handle, nodeId, dx, dy, scrollOut);
        if (deferredScrolls == deferredScrollIds.length) {
            deferredScrollIds = Arrays.copyOf(deferredScrollIds, deferredScrolls * 2);
            deferredScrollDeltas = Arrays.copyOf(deferredScrollDeltas, deferredScrolls * 4);
        }
        deferredScrollIds[deferredScrolls] = nodeId;
        deferredScrollDeltas[deferredScrolls * 2] = dx;
        deferredScrollDeltas[deferredScrolls * 2 + 1] = dy;
        deferredScrolls++;
        return NvRuntimeAbi.STATUS_OK;
    }

    /**
     * Ticks the runtime and hands each changed frame to the consumer, then applies what the
     * consumer deferred (scrolls, events) and delivers the frames those cause, up to
     * {@link #MAX_FRAMES_PER_RENDER} (the rest is posted to the owner thread). Returns {@code true}
     * when a frame was delivered. Inside {@code onFrame} it only schedules a render. A
     * {@link #close} requested inside {@code onFrame} runs when the frame ends, also when the
     * consumer throws (the exception then propagates).
     */
    public boolean render() {
        if (handle == 0L) return false;
        if (inFrame) {
            needsFrame = true;
            return false;
        }
        boolean delivered = false;
        rendering = true;
        try {
            for (int frames = 0; handle != 0L; frames++) {
                if (frames == MAX_FRAMES_PER_RENDER) {
                    onWake();  // more work is pending: continue on a later owner-thread turn
                    break;
                }
                if (!deliverFrame()) break;
                delivered = true;
                if (handle == 0L || closeAfterFrame || (!replayDeferred() && !needsFrame)) break;
            }
        } finally {
            rendering = false;
            if (closeAfterFrame) close();
        }
        return delivered;
    }

    /**
     * One tick + (when changed) one acquired frame handed to the consumer. A frame the reader
     * rejects (malformed, e.g. from a broken pairing server) is skipped, not thrown at the host:
     * {@link #lastError} says why, and the next published frame is read as a gap.
     */
    private boolean deliverFrame() {
        tickOut[0] = 0;
        tickOut[1] = NvRuntimeAbi.TICK_DEMAND_IDLE;
        tickOut[2] = 0;
        final long nowNanos = System.nanoTime();
        final int st = NativeRuntime.tickEx(
                handle, tickSeconds(nowNanos), elapsedMs(clockOriginNanos, nowNanos), tickOut);
        if (st != NvRuntimeAbi.STATUS_OK) {
            hasLastTick = false;
            if (frameScheduler != null) frameScheduler.cancel();
            return false;
        }
        final int demand = tickOut[1];
        if (demand != NvRuntimeAbi.TICK_DEMAND_NEXT_FRAME) hasLastTick = false;
        dispatchTickDemand(demand, tickOut[2], frameScheduler, scheduledTickTask, wakeFallbackTask);
        if ((tickOut[0] == 0 && !needsFrame) || consumer == null) {
            drainEmittedIfListening();
            return false;
        }
        header[NvJniFrame.H_TABLE_COUNT] = 0L;
        int acq = NativeRuntime.acquireScene(handle, header, slabs);
        if (acq == NvRuntimeAbi.STATUS_INVALID_ARG) {
            final int needed = (int) Math.min(header[NvJniFrame.H_TABLE_COUNT], NvJniFrame.MAX_TABLES);
            if (needed > 0
                    && (header.length < NvJniFrame.headerLen(needed)
                            || slabs.length < NvJniFrame.slabsLen(needed))) {
                final int cap = Math.min(NvJniFrame.MAX_TABLES, Math.max(needed, INITIAL_TABLE_CAPACITY));
                header = new long[NvJniFrame.headerLen(cap)];
                slabs = new ByteBuffer[NvJniFrame.slabsLen(cap)];
                acq = NativeRuntime.acquireScene(handle, header, slabs);
            }
        }
        if (acq != NvRuntimeAbi.STATUS_OK) {
            return false;
        }
        inFrame = true;
        boolean ok = false;
        try {
            needsFrame = false;  // retrying a rejected frame would fail the same way
            try {
                reader.attach(header, slabs);
            } catch (SceneException e) {
                frameError = "rejected a malformed frame: " + e.getMessage();
                return false;
            }
            frameError = null;
            consumer.onFrame(reader, this);
            ok = true;
        } finally {
            final int packedTables = (int) Math.max(0L, Math.min(header[NvJniFrame.H_TABLE_COUNT], NvJniFrame.MAX_TABLES));
            reader.detach();
            Arrays.fill(slabs, 0, Math.min(slabs.length, NvJniFrame.slabsLen(packedTables)), null);
            NativeRuntime.releaseScene(handle);
            inFrame = false;
        }
        drainEmittedIfListening();
        return ok;
    }

    /** Non-negative milliseconds elapsed since {@code originNanos} (safe for negative/wrapped {@code System.nanoTime}). */
    public static long elapsedMs(long originNanos, long nowNanos) {
        final long diff = nowNanos - originNanos;
        return diff <= 0L ? 0L : diff / 1_000_000L;
    }

    /** Clamps elapsed nanoseconds to {@code [0, MAX_TICK_SECONDS]}. */
    public static float clampTickSeconds(long deltaNanos) {
        if (deltaNanos <= 0L) return 0f;
        return Math.min(deltaNanos / 1e9f, MAX_TICK_SECONDS);
    }

    /** Applies one {@code tickEx} demand outcome to {@code scheduler}. */
    public static void dispatchTickDemand(int demand, int nextTickMs, FrameScheduler scheduler, Runnable task) {
        dispatchTickDemand(demand, nextTickMs, scheduler, task, null);
    }

    /** Applies one {@code tickEx} demand outcome, falling back to {@code fallbackWake} when {@code scheduler} is null. */
    public static void dispatchTickDemand(
            int demand, int nextTickMs, FrameScheduler scheduler, Runnable task, Runnable fallbackWake) {
        if (scheduler == null) {
            if (demand == NvRuntimeAbi.TICK_DEMAND_NEXT_FRAME && fallbackWake != null) {
                fallbackWake.run();
            }
            return;
        }
        if (demand == NvRuntimeAbi.TICK_DEMAND_NEXT_FRAME) {
            scheduler.postNextFrame(task);
        } else if (demand == NvRuntimeAbi.TICK_DEMAND_AFTER_MS) {
            scheduler.postDelayed(task, Math.max(1L, Integer.toUnsignedLong(nextTickMs)));
        } else {
            scheduler.cancel();
        }
    }

    /** Seconds since the previous tick, clamped to {@code [0, MAX_TICK_SECONDS]} (0 on the first). */
    private float tickSeconds(long now) {
        final boolean hadPrev = hasLastTick;
        final long prev = lastTickNanos;
        lastTickNanos = now;
        hasLastTick = true;
        if (!hadPrev) return 0f;
        return clampTickSeconds(now - prev);
    }

    private void onScheduledTick() {
        if (handle == 0L) return;
        if (rendering) {
            needsFrame = true;
            return;
        }
        render();
    }

    /** Replays deferred scrolls and dispatches deferred events; {@code true} when a scroll ran. */
    private boolean replayDeferred() {
        final boolean scrolled = deferredScrolls > 0;
        for (int i = 0; i < deferredScrolls; i++) {
            NativeRuntime.scrollBy(handle, deferredScrollIds[i], deferredScrollDeltas[i * 2],
                    deferredScrollDeltas[i * 2 + 1], scrollOut);
        }
        deferredScrolls = 0;
        dispatchPending();
        return scrolled;
    }

    /**
     * Bytes of resource {@code id} in the frame being consumed (a private duplicate: callers may
     * move its position freely), or {@code null} outside {@code onFrame} / for dead ids; the kind
     * lands in {@link #resourceKind}.
     */
    @Override
    public ByteBuffer resource(int id) {
        kind[0] = 0L;
        if (!inFrame || handle == 0L) return null;
        final ByteBuffer b = NativeRuntime.resource(handle, id, kind);
        return b == null ? null : b.duplicate();
    }

    @Override
    public Key64 resourceKind() {
        return Key64.of(kind[0]);
    }

    private void onWake() {
        if (renderPosted.compareAndSet(false, true)) ownerThread.execute(this::runPostedRender);
    }

    /**
     * The posted {@link #render}. A synchronous executor runs it inline, possibly from inside a
     * render loop that hit {@link #MAX_FRAMES_PER_RENDER}: nesting would recurse without bound
     * while frames keep coming, so the remaining frames wait for the next wake / send / render.
     */
    private void runPostedRender() {
        renderPosted.set(false);
        if (rendering) {
            needsFrame = true;
            return;
        }
        render();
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
        if (inFrame) {
            closeAfterFrame = true;
            return;
        }
        closeAfterFrame = false;
        final long h = handle;
        if (h == 0L) return;
        // Clear and drain cross-thread callbacks BEFORE acquiring `handleLock`: in-flight
        // callbacks may call `completeHostRequest`/`pushHostEvent`/`publishHostChannel`/`isPaired`
        // (which synchronize on `handleLock`), so draining outside the lock prevents AB-BA
        // deadlock against `NativeRuntime.destroy`. Only the owner thread can install callbacks
        // or close, so no new callback can start once cleared here.
        if (frameScheduler != null) frameScheduler.cancel();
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
