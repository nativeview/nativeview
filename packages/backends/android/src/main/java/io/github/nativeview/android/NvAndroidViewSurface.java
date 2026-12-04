package io.github.nativeview.android;

import android.content.Context;
import android.content.res.Configuration;
import android.os.Handler;
import android.os.Looper;
import android.util.DisplayMetrics;
import android.view.Choreographer;
import android.view.KeyEvent;
import android.view.View;
import android.widget.FrameLayout;

import io.github.nativeview.host.AndroidKeys;
import io.github.nativeview.host.BinCodecException;
import io.github.nativeview.host.EventRingReader;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.FrameScheduler;
import io.github.nativeview.host.KeySend;
import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.RuntimeSurface;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SurfaceMeasure;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;

import java.nio.ByteBuffer;
import java.util.concurrent.Executor;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.BooleanSupplier;

/**
 * Reusable pure-Android {@link FrameLayout} surface hosting one {@link RuntimeSurface} through
 * native Android Views ({@link NvSceneRenderer}) with zero Jetpack Compose and zero AndroidX
 * dependencies.
 *
 * <p>Safe to construct programmatically with any {@link Context} (an {@code Activity},
 * {@code ContextWrapper} such as React Native's {@code ThemedReactContext}, or an
 * {@code Application} context) for embedding inside standalone Activities ({@code NvMainActivity}),
 * React Native Fabric {@code ViewManager}s, or NitroUI {@code NativeView} wrappers.
 *
 * <p>Supports Model A intrinsic sizing in {@link #onMeasure} via
 * {@code NV_IFACE_LAYOUT::measure_surface}, binary {@code NvBinValue} prop updates via
 * {@link #setPropsBytes}, raw binary outbound event streaming via {@link #setOnEmittedEvent},
 * live {@code nv dev --pair} hot reload via {@link #pair}, and deterministic teardown via
 * {@link #destroy}.
 */
public final class NvAndroidViewSurface extends FrameLayout {
    /** Receives each outbound app event drained from {@code NV_IFACE_COMPONENT::drain_emitted_events}. */
    @FunctionalInterface
    public interface EmittedEventListener {
        /**
         * @param eventName custom event name (empty string for non-custom events)
         * @param payloadBytes raw {@code NvBinValue} (or event arena) payload bytes
         */
        void onEmittedEvent(String eventName, byte[] payloadBytes);
    }

    /** Internal runtime abstraction: {@link RuntimeBackend} in production, fakes in Robolectric tests. */
    interface SurfaceBackend extends FrameHost, AutoCloseable {
        @FunctionalInterface
        interface FrameListener {
            void onFrame(SceneReader scene, FrameHost host);
        }

        void setFrameListener(FrameListener listener);
        void setEmittedEventConsumer(RuntimeSurface.EmittedEventConsumer consumer);
        int attachApp(String libraryPath, boolean carryState);
        int attachAppSymbol(String libraryPath, String symbolName, boolean carryState);
        int detachApp();
        int pair(String uri, String token);
        int unpair();
        boolean isPaired();
        int setViewport(float widthDp, float heightDp, float density);
        int setTextMeasurer(NativeRuntime.TextMeasurer measurer);
        int setProps(byte[] binMap, boolean[] outChanged);
        byte[] drainEmittedEvents();
        int measureSurface(float minWidthDp, float minHeightDp, float maxWidthDp, float maxHeightDp, int flags, float[] outMeasure);
        SurfaceMeasure measureSurface(float minWidthDp, float minHeightDp, float maxWidthDp, float maxHeightDp, int flags);
        int setIntrinsicSizeInvalidatedListener(Runnable listener);
        int pushHostEvent(int serviceId, int eventId, byte[] payload);
        boolean render();
        String lastError();
        RuntimeSurface runtimeSurface();

        @Override
        void close();
    }

    private static final float DEFAULT_WIDTH_DP = 412f;
    private static final float DEFAULT_HEIGHT_DP = 915f;
    /** Clamped to {@link View#MEASURED_SIZE_MASK} (24-bit measured size, also safely within 30-bit MeasureSpec). */
    private static final int MAX_MEASURE_PX = MEASURED_SIZE_MASK;
    private static final AtomicInteger NEXT_SURFACE_ID = new AtomicInteger(1);
    private static volatile boolean nativeLoaded;

    private final Handler main;
    private final int surfaceId;
    private final SurfaceBackend backend;
    private final NvSceneRenderer renderer;
    private final NvBackCloseRequest back;
    private final NvWindowInsetsBridge insetsBridge;
    private final KeySend keySend = new KeySend();
    private final EventRingReader eventRingReader = new EventRingReader();
    private final boolean[] propsChanged = new boolean[1];
    private final float[] measureOut = new float[4];
    private final int[] focusTargetOut = new int[1];
    private final int[] focusFlagsOut = new int[1];
    private final AtomicBoolean intrinsicLayoutPosted = new AtomicBoolean();
    private final Runnable intrinsicLayoutTask = this::runIntrinsicLayoutInvalidation;

    private EmittedEventListener emittedEventListener;
    private Runnable onIntrinsicSizeInvalidated;
    private KeyEvent activeActivityKeyEvent;
    private int emittedDispatchDepth;
    private float density;
    private float lastDensity;
    private int lastWidthPx;
    private int lastHeightPx;
    private boolean destroyed;

    /** Creates an embeddable NV surface view with an automatically assigned surface id. */
    public NvAndroidViewSurface(Context context) {
        this(context, NEXT_SURFACE_ID.getAndIncrement());
    }

    /** Creates an embeddable NV surface view bound to an explicit {@code surfaceId}. */
    public NvAndroidViewSurface(Context context, int surfaceId) {
        this(context, surfaceId, new NvAndroidComponentRegistry());
    }

    /** Creates an embeddable NV surface view bound to {@code surfaceId} and pre-registered components. */
    public NvAndroidViewSurface(Context context, int surfaceId, NvAndroidComponentRegistry components) {
        this(context, surfaceId, new Handler(Looper.getMainLooper()), components);
    }

    private NvAndroidViewSurface(Context context, int surfaceId, Handler mainHandler, NvAndroidComponentRegistry components) {
        this(context, surfaceId, mainHandler, createNativeBackend(context, surfaceId, mainHandler), components);
    }

    /** Test-injectable constructor avoiding native {@code System.loadLibrary} under Robolectric. */
    NvAndroidViewSurface(Context context, int surfaceId, SurfaceBackend backend) {
        this(context, surfaceId, new Handler(Looper.getMainLooper()), backend, new NvAndroidComponentRegistry());
    }

    private NvAndroidViewSurface(
            Context context,
            int surfaceId,
            Handler mainHandler,
            SurfaceBackend backend,
            NvAndroidComponentRegistry components) {
        super(context);
        this.main = mainHandler;
        this.surfaceId = surfaceId > 0 ? surfaceId : 1;
        this.backend = backend;
        this.density = readDensity(context);
        this.renderer = new NvSceneRenderer(context, this, density, components);
        this.back = new NvBackCloseRequest(context, (down, code, flags) -> sendKey(down, code, 0, flags));
        this.insetsBridge = new NvWindowInsetsBridge(this, density, (serviceId, eventId, payload) -> {
            if (!destroyed) backend.pushHostEvent(serviceId, eventId, payload);
        });
        backend.setFrameListener((scene, host) -> {
            renderer.apply(scene, host);
            if (!destroyed && isAttachedToWindow()) back.update(renderer.closeTarget());
        });
        backend.setTextMeasurer(new NvTextMeasurer());
        backend.setIntrinsicSizeInvalidatedListener(this::scheduleIntrinsicLayout);
    }

    private static SurfaceBackend createNativeBackend(Context context, int surfaceId, Handler mainHandler) {
        ensureNativeLoaded();
        final float d = readDensity(context);
        final DisplayMetrics metrics = context != null && context.getResources() != null
                ? context.getResources().getDisplayMetrics() : null;
        final float widthDp = metrics != null && metrics.widthPixels > 0 ? metrics.widthPixels / d : DEFAULT_WIDTH_DP;
        final float heightDp = metrics != null && metrics.heightPixels > 0 ? metrics.heightPixels / d : DEFAULT_HEIGHT_DP;
        final Executor ownerThread = mainHandler::post;
        final int id = surfaceId > 0 ? surfaceId : 1;
        final FrameScheduler scheduler = createAndroidFrameScheduler(mainHandler);
        return new RuntimeBackend(new RuntimeSurface(id, widthDp, heightDp, d, ownerThread, scheduler));
    }

    /** Android {@link FrameScheduler} pacing {@code NEXT_FRAME} via {@link Choreographer} and {@code AFTER_MS} via {@link Handler}. */
    static FrameScheduler createAndroidFrameScheduler(Handler mainHandler) {
        return new FrameScheduler() {
            private Runnable pendingFrame;
            private Runnable pendingDelayed;
            private final Choreographer.FrameCallback frameCb = frameTimeNanos -> {
                final Runnable task = pendingFrame;
                pendingFrame = null;
                if (task != null) task.run();
            };

            @Override
            public void postNextFrame(Runnable task) {
                cancel();
                pendingFrame = task;
                Choreographer.getInstance().postFrameCallback(frameCb);
            }

            @Override
            public void postDelayed(Runnable task, long delayMs) {
                cancel();
                final Runnable wrapped = () -> {
                    pendingDelayed = null;
                    task.run();
                };
                pendingDelayed = wrapped;
                mainHandler.postDelayed(wrapped, Math.max(1L, delayMs));
            }

            @Override
            public void cancel() {
                if (pendingFrame != null) {
                    Choreographer.getInstance().removeFrameCallback(frameCb);
                    pendingFrame = null;
                }
                if (pendingDelayed != null) {
                    mainHandler.removeCallbacks(pendingDelayed);
                    pendingDelayed = null;
                }
            }
        };
    }

    private static void ensureNativeLoaded() {
        if (nativeLoaded) return;
        synchronized (NvAndroidViewSurface.class) {
            if (!nativeLoaded) {
                System.loadLibrary("nv_android_shell");
                nativeLoaded = true;
            }
        }
    }

    private static float readDensity(Context context) {
        final DisplayMetrics metrics = context != null && context.getResources() != null
                ? context.getResources().getDisplayMetrics() : null;
        final float d = metrics != null ? metrics.density : 1f;
        return Float.isFinite(d) && d > 0f ? d : 1f;
    }

    public int getSurfaceId() {
        return surfaceId;
    }

    public boolean isDestroyed() {
        return destroyed;
    }

    /** Registers a pluggable {@link NvAndroidComponent} on this surface's renderer. */
    public void registerComponent(NvAndroidComponent component) {
        renderer.registerComponent(component);
    }

    /** Returns the underlying {@link RuntimeSurface}, or {@code null} when destroyed or test-backed. */
    public RuntimeSurface runtimeSurface() {
        return destroyed ? null : backend.runtimeSurface();
    }

    /** Loads an app {@code .so} exporting {@code nv_get_interface} and renders its initial frame on success. */
    public int attachApp(String libraryPath, boolean carryState) {
        if (destroyed) return NvRuntimeAbi.STATUS_INVALID_ARG;
        final int status = backend.attachApp(libraryPath, carryState);
        if (status == NvRuntimeAbi.STATUS_OK) backend.render();
        return status;
    }

    /**
     * Resolves {@code symbolName} ({@code null}/empty defaults to {@code "nv_get_interface"})
     * from {@code libraryPath} ({@code null}/empty searches already-loaded process libraries),
     * attaches it, and renders its initial frame on success.
     */
    public int attachAppSymbol(String libraryPath, String symbolName, boolean carryState) {
        if (destroyed) return NvRuntimeAbi.STATUS_INVALID_ARG;
        final int status = backend.attachAppSymbol(libraryPath, symbolName, carryState);
        if (status == NvRuntimeAbi.STATUS_OK) backend.render();
        return status;
    }

    /** Detaches any running local app from this surface and clears stale Views and Back hooks. */
    public int detachApp() {
        if (destroyed) return NvRuntimeAbi.STATUS_INVALID_ARG;
        final int status = backend.detachApp();
        if (status == NvRuntimeAbi.STATUS_OK) {
            renderer.clear();
            back.close();
        }
        return status;
    }

    /** Connects to an {@code nv dev --pair} endpoint for live hot reload and renders on success. */
    public int pair(String uri, String token) {
        if (destroyed) return NvRuntimeAbi.STATUS_INVALID_ARG;
        final int status = backend.pair(uri, token);
        if (status == NvRuntimeAbi.STATUS_OK) backend.render();
        return status;
    }

    /** Disconnects any active pairing session and clears stale Views and Back hooks. */
    public int unpair() {
        if (destroyed) return NvRuntimeAbi.STATUS_INVALID_ARG;
        final int status = backend.unpair();
        if (status == NvRuntimeAbi.STATUS_OK) {
            renderer.clear();
            back.close();
        }
        return status;
    }

    public boolean isPaired() {
        return !destroyed && backend.isPaired();
    }

    public String lastError() {
        return destroyed ? "" : backend.lastError();
    }

    /** Ticks the runtime and reconciles any pending frame into native Views. */
    public boolean render() {
        return !destroyed && backend.render();
    }

    /**
     * Forwards binary {@code NvBinValue} map bytes directly to {@code NV_IFACE_COMPONENT::set_props}
     * (zero JSON / {@code ReadableMap} boxing) and renders when the app reports a change.
     */
    public boolean setPropsBytes(byte[] mapBytes) {
        if (destroyed) return false;
        propsChanged[0] = false;
        final int status = backend.setProps(mapBytes, propsChanged);
        if (status != NvRuntimeAbi.STATUS_OK) return false;
        if (propsChanged[0]) backend.render();
        return true;
    }

    /** Dispatches a named {@code nv.custom} event with optional raw {@code NvBinValue} payload bytes. */
    public int dispatchCustomEvent(String name, byte[] payload) {
        return dispatchCustomEvent(name, payload, 0);
    }

    /** Dispatches a named {@code nv.custom} event targeted at {@code nodeId}. */
    public int dispatchCustomEvent(String name, byte[] payload, int nodeId) {
        if (destroyed || name == null || name.isEmpty()) return NvRuntimeAbi.STATUS_INVALID_ARG;
        return backend.send(ring -> ring.custom(nodeId, NvSceneRenderer.now(), name, payload));
    }

    /**
     * Installs ({@code null} clears) the listener receiving outbound app events decoded from
     * {@code NV0V} v2 batches drained via {@code NV_IFACE_COMPONENT::drain_emitted_events}.
     */
    public void setOnEmittedEvent(EmittedEventListener listener) {
        final boolean hadListener = emittedEventListener != null;
        emittedEventListener = listener;
        final boolean hasListener = listener != null;
        if (!destroyed && hadListener != hasListener) {
            backend.setEmittedEventConsumer(hasListener ? this::dispatchEmittedBatch : null);
        }
    }

    /** Manually drains pending outbound app events as a raw {@code NV0V} v2 byte array, or {@code null}. */
    public byte[] drainEmittedEvents() {
        return destroyed ? null : backend.drainEmittedEvents();
    }

    /** Installs ({@code null} clears) an optional callback fired on the UI thread after intrinsic size invalidates. */
    public void setOnIntrinsicSizeInvalidated(Runnable listener) {
        onIntrinsicSizeInvalidated = listener;
    }

    /** Measures the surface in logical dp via {@code NV_IFACE_LAYOUT::measure_surface}. */
    public SurfaceMeasure measureSurface(
            float minWidthDp, float minHeightDp, float maxWidthDp, float maxHeightDp, int flags) {
        if (destroyed) return null;
        return backend.measureSurface(minWidthDp, minHeightDp, maxWidthDp, maxHeightDp, flags);
    }

    /** Returns the realized Android {@link View} for {@code nodeId}, or {@code null}. */
    public View findNativeViewForNodeId(int nodeId) {
        return renderer.viewOf(nodeId);
    }

    /**
     * Handles close-request keys ({@code Back} / {@code Escape}) and forwards plain W3C key events
     * to the focused node. Called automatically by {@link #dispatchKeyEvent}, and directly by
     * hosting Activities that want surface-wide key routing before window focus is established.
     */
    public boolean handleKeyEvent(KeyEvent event) {
        if (destroyed || event == null) return false;
        final int code = event.getKeyCode();
        if (NvBackCloseRequest.isCloseKey(code)) {
            return back.onCloseKey(event, renderer.closeTarget(), modifiers(event));
        }
        final int action = event.getAction();
        if (action == KeyEvent.ACTION_DOWN || action == KeyEvent.ACTION_UP) {
            sendKey(action == KeyEvent.ACTION_DOWN, code, event.getUnicodeChar(), modifiers(event));
            if (destroyed) return false;
        }
        if (action == KeyEvent.ACTION_DOWN
                && code == KeyEvent.KEYCODE_TAB
                && !event.isCtrlPressed()
                && !event.isAltPressed()
                && !event.isMetaPressed()) {
            return handleTabFocus(event.isShiftPressed());
        }
        return false;
    }

    private boolean handleTabFocus(boolean reverse) {
        final int cur = renderer.nodeIdOf(findFocus());
        final int dir = reverse ? NvRuntimeAbi.FOCUS_DIR_PREV : NvRuntimeAbi.FOCUS_DIR_NEXT;
        final int flags = NvRuntimeAbi.FOCUS_TRAVERSE_NO_WRAP | NvRuntimeAbi.FOCUS_TRAVERSE_SCROLL_INTO_VIEW;
        focusTargetOut[0] = 0;
        focusFlagsOut[0] = 0;
        final int st = backend.focusTraverse(cur, dir, flags, focusTargetOut, focusFlagsOut);
        if (st != NvRuntimeAbi.STATUS_OK) return false;
        if ((focusFlagsOut[0] & NvRuntimeAbi.FOCUS_TRAVERSE_OUT_SCROLLED) != 0) {
            backend.render();
            if (destroyed) return false;
        }
        final int target = focusTargetOut[0];
        final boolean trapped = (focusFlagsOut[0] & NvRuntimeAbi.FOCUS_TRAVERSE_OUT_TRAPPED) != 0;
        if (target == 0) return trapped;
        if (renderer.focusNode(target)) return true;
        return trapped;
    }

    /**
     * Routes an Activity-level {@code dispatchKeyEvent} through this surface without duplicating
     * delivery when {@code superDispatch} subsequently enters {@link #dispatchKeyEvent(KeyEvent)}.
     */
    public boolean dispatchActivityKeyEvent(KeyEvent event, BooleanSupplier superDispatch) {
        if (event == null) return superDispatch.getAsBoolean();
        if (handleKeyEvent(event)) return true;
        final KeyEvent prev = activeActivityKeyEvent;
        activeActivityKeyEvent = event;
        try {
            return superDispatch.getAsBoolean();
        } finally {
            activeActivityKeyEvent = prev;
        }
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        if (event != null && event != activeActivityKeyEvent && handleKeyEvent(event)) return true;
        return super.dispatchKeyEvent(event);
    }

    private static int clampMeasurePx(double px) {
        if (!Double.isFinite(px) || px <= 0.0) return 0;
        return px >= MAX_MEASURE_PX ? MAX_MEASURE_PX : (int) Math.ceil(px);
    }

    @Override
    protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        final int wMode = MeasureSpec.getMode(widthMeasureSpec);
        final int hMode = MeasureSpec.getMode(heightMeasureSpec);
        if (destroyed || (wMode == MeasureSpec.EXACTLY && hMode == MeasureSpec.EXACTLY)) {
            super.onMeasure(widthMeasureSpec, heightMeasureSpec);
            return;
        }
        final int wSize = MeasureSpec.getSize(widthMeasureSpec);
        final int hSize = MeasureSpec.getSize(heightMeasureSpec);
        final int padX = getPaddingLeft() + getPaddingRight();
        final int padY = getPaddingTop() + getPaddingBottom();
        final float minW = wMode == MeasureSpec.EXACTLY ? Math.max(0, wSize - padX) / density : 0f;
        final float maxW = wMode == MeasureSpec.UNSPECIFIED
                ? Float.POSITIVE_INFINITY : Math.max(0, wSize - padX) / density;
        final float minH = hMode == MeasureSpec.EXACTLY ? Math.max(0, hSize - padY) / density : 0f;
        final float maxH = hMode == MeasureSpec.UNSPECIFIED
                ? Float.POSITIVE_INFINITY : Math.max(0, hSize - padY) / density;
        final int flags = NvRuntimeAbi.MEASURE_FLAG_DRY_RUN
                | (wMode == MeasureSpec.UNSPECIFIED && hMode == MeasureSpec.UNSPECIFIED
                ? NvRuntimeAbi.MEASURE_FLAG_IDEAL : 0);
        final int st = backend.measureSurface(minW, minH, maxW, maxH, flags, measureOut);
        if (st != NvRuntimeAbi.STATUS_OK
                || !Float.isFinite(measureOut[0]) || !Float.isFinite(measureOut[1])) {
            super.onMeasure(widthMeasureSpec, heightMeasureSpec);
            return;
        }
        final int desiredW = Math.max(getSuggestedMinimumWidth(),
                clampMeasurePx((double) Math.max(0f, measureOut[0]) * density + padX));
        final int desiredH = Math.max(getSuggestedMinimumHeight(),
                clampMeasurePx((double) Math.max(0f, measureOut[1]) * density + padY));
        final int resolvedW = wMode == MeasureSpec.EXACTLY
                ? wSize : Math.min(MAX_MEASURE_PX, resolveSize(desiredW, widthMeasureSpec));
        final int resolvedH = hMode == MeasureSpec.EXACTLY
                ? hSize : Math.min(MAX_MEASURE_PX, resolveSize(desiredH, heightMeasureSpec));
        super.onMeasure(
                MeasureSpec.makeMeasureSpec(resolvedW, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(resolvedH, MeasureSpec.EXACTLY));
        setMeasuredDimension(resolvedW, resolvedH);
    }

    @Override
    protected void onSizeChanged(int w, int h, int oldw, int oldh) {
        super.onSizeChanged(w, h, oldw, oldh);
        updateViewport(w, h);
    }

    @Override
    protected void onConfigurationChanged(Configuration newConfig) {
        super.onConfigurationChanged(newConfig);
        if (destroyed) return;
        final DisplayMetrics metrics = getResources() != null ? getResources().getDisplayMetrics() : null;
        final float nextDensity = (newConfig != null && newConfig.densityDpi > 0)
                ? (newConfig.densityDpi / (float) DisplayMetrics.DENSITY_DEFAULT)
                : readDensity(getContext());
        final boolean densityChanged =
                Float.isFinite(nextDensity) && nextDensity > 0f && Math.abs(nextDensity - density) > 1e-4f;
        if (densityChanged) {
            density = nextDensity;
            renderer.setDensity(density);
            insetsBridge.setDensity(density);
            final int w = getWidth() > 0 ? getWidth() : (metrics != null ? metrics.widthPixels : 0);
            final int h = getHeight() > 0 ? getHeight() : (metrics != null ? metrics.heightPixels : 0);
            if (w > 0 && h > 0) {
                lastWidthPx = w;
                lastHeightPx = h;
                lastDensity = density;
                backend.setViewport(w / density, h / density, density);
            }
            requestLayout();
        }
        backend.render();
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        if (destroyed) return;
        insetsBridge.attach();
        back.update(renderer.closeTarget());
        if (getWidth() > 0 && getHeight() > 0) {
            updateViewport(getWidth(), getHeight());
        }
    }

    @Override
    protected void onDetachedFromWindow() {
        insetsBridge.detach();
        back.close();
        main.removeCallbacksAndMessages(null);
        intrinsicLayoutPosted.set(false);
        super.onDetachedFromWindow();
    }

    /**
     * Deterministically destroys the underlying {@link RuntimeSurface}, drops all native views and
     * Direct-FFI leases, and clears window/back listeners. Idempotent; safe inside {@code onFrame}
     * (defers native handle teardown until frame end) and refuses off-thread calls cleanly.
     */
    public void destroy() {
        if (destroyed) return;
        // Close first: checks owner thread before mutating state and defers cleanly inside onFrame.
        backend.close();
        destroyed = true;
        emittedEventListener = null;
        onIntrinsicSizeInvalidated = null;
        try {
            backend.setEmittedEventConsumer(null);
        } finally {
            insetsBridge.detach();
            renderer.clear();
            back.close();
            main.removeCallbacksAndMessages(null);
            intrinsicLayoutPosted.set(false);
        }
    }

    private void updateViewport(int widthPx, int heightPx) {
        if (destroyed || widthPx <= 0 || heightPx <= 0
                || (widthPx == lastWidthPx && heightPx == lastHeightPx && density == lastDensity)) {
            return;
        }
        lastWidthPx = widthPx;
        lastHeightPx = heightPx;
        lastDensity = density;
        backend.setViewport(widthPx / density, heightPx / density, density);
        backend.render();
    }

    private void dispatchEmittedBatch(byte[] nv0vBatch) {
        if (destroyed || emittedEventListener == null || nv0vBatch == null || nv0vBatch.length == 0) return;
        final EventRingReader reader = emittedDispatchDepth == 0 ? eventRingReader : new EventRingReader();
        emittedDispatchDepth++;
        try {
            try {
                reader.attach(nv0vBatch);
            } catch (BinCodecException ignored) {
                return;
            }
            for (int i = 0; i < reader.count(); i++) {
                final EmittedEventListener cur = emittedEventListener;
                if (destroyed || cur == null) break;
                final long tableBits = reader.tableBits(i);
                final int flags = reader.flags(i);
                final boolean custom = tableBits == NvAbi.TABLE_CUSTOM.value()
                        && (flags & NvAbi.EVENT_FLAG_CUSTOM_NAMED) != 0;
                final String name = custom ? reader.customName(i) : "";
                final byte[] payload = custom ? reader.customData(i) : reader.bytes(i);
                cur.onEmittedEvent(name, payload);
            }
        } finally {
            reader.detach();
            emittedDispatchDepth--;
        }
    }

    private void scheduleIntrinsicLayout() {
        if (destroyed) return;
        if (intrinsicLayoutPosted.compareAndSet(false, true)) {
            main.post(intrinsicLayoutTask);
        }
    }

    private void runIntrinsicLayoutInvalidation() {
        intrinsicLayoutPosted.set(false);
        if (destroyed) return;
        requestLayout();
        final Runnable listener = onIntrinsicSizeInvalidated;
        if (listener != null) listener.run();
    }

    private void sendKey(boolean down, int code, int unicodeChar, int flags) {
        if (destroyed) return;
        final int kind = down ? NvAbi.INTERACTION_EVENT_KEY_DOWN : NvAbi.INTERACTION_EVENT_KEY_UP;
        final String key = AndroidKeys.key(code, unicodeChar);
        final String physical = AndroidKeys.code(code);
        keySend.send(backend, kind, renderer.nodeIdOf(findFocus()), NvSceneRenderer.now(), key, physical, flags, code);
    }

    private static int modifiers(KeyEvent e) {
        return (e.isMetaPressed() ? NvAbi.EVENT_FLAG_MOD_META : 0)
                | (e.isCtrlPressed() ? NvAbi.EVENT_FLAG_MOD_CTRL : 0)
                | (e.isAltPressed() ? NvAbi.EVENT_FLAG_MOD_ALT : 0)
                | (e.isShiftPressed() ? NvAbi.EVENT_FLAG_MOD_SHIFT : 0)
                | (e.getRepeatCount() > 0 ? NvAbi.EVENT_FLAG_MOD_REPEAT : 0);
    }

    /** Production {@link SurfaceBackend} backed directly by {@link RuntimeSurface}. */
    private static final class RuntimeBackend implements SurfaceBackend {
        private final RuntimeSurface surface;

        RuntimeBackend(RuntimeSurface surface) {
            this.surface = surface;
        }

        @Override public void setFrameListener(FrameListener l) { surface.setFrameConsumer(l::onFrame); }
        @Override public void setEmittedEventConsumer(RuntimeSurface.EmittedEventConsumer c) { surface.setEmittedEventConsumer(c); }
        @Override public int attachApp(String p, boolean carry) { return surface.attachApp(p, carry); }
        @Override public int attachAppSymbol(String p, String s, boolean carry) { return surface.attachAppSymbol(p, s, carry); }
        @Override public int detachApp() { return surface.detachApp(); }
        @Override public int pair(String uri, String token) { return surface.pair(uri, token); }
        @Override public int unpair() { return surface.unpair(); }
        @Override public boolean isPaired() { return surface.isPaired(); }
        @Override public int setViewport(float w, float h, float d) { return surface.setViewport(w, h, d); }
        @Override public int setTextMeasurer(NativeRuntime.TextMeasurer m) { return surface.setTextMeasurer(m); }
        @Override public int setProps(byte[] map, boolean[] changed) { return surface.setProps(map, changed); }
        @Override public byte[] drainEmittedEvents() { return surface.drainEmittedEvents(); }
        @Override public int measureSurface(float minW, float minH, float maxW, float maxH, int f, float[] out) {
            return surface.measureSurface(minW, minH, maxW, maxH, f, out);
        }
        @Override public SurfaceMeasure measureSurface(float minW, float minH, float maxW, float maxH, int f) {
            return surface.measureSurface(minW, minH, maxW, maxH, f);
        }
        @Override public int setIntrinsicSizeInvalidatedListener(Runnable l) { return surface.setIntrinsicSizeInvalidatedListener(l); }
        @Override public int pushHostEvent(int sid, int eid, byte[] pay) { return surface.hostIngress().pushHostEvent(sid, eid, pay); }
        @Override public boolean render() { return surface.render(); }
        @Override public String lastError() { return surface.lastError(); }
        @Override public RuntimeSurface runtimeSurface() { return surface; }
        @Override public int send(EventWriter writer) { return surface.send(writer); }
        @Override public boolean dispatchesSynchronously() { return surface.dispatchesSynchronously(); }
        @Override public int scrollBy(int nodeId, float dx, float dy) { return surface.scrollBy(nodeId, dx, dy); }
        @Override public long pressHit(float x, float y) { return surface.pressHit(x, y); }
        @Override public int focusTraverse(int cur, int dir, int flags, int[] outTarget, int[] outFlags) {
            return surface.focusTraverse(cur, dir, flags, outTarget, outFlags);
        }
        @Override public ByteBuffer resource(int id) { return surface.resource(id); }
        @Override public io.github.nativeview.host.Key64 resourceKind() { return surface.resourceKind(); }
        @Override public void close() { surface.close(); }
    }
}
