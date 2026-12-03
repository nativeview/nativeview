package dev.nve.android;

import android.content.Context;
import android.content.res.Configuration;
import android.os.Handler;
import android.os.Looper;
import android.util.DisplayMetrics;
import android.view.KeyEvent;
import android.view.View;
import android.widget.FrameLayout;

import dev.nve.host.AndroidKeys;
import dev.nve.host.BinCodecException;
import dev.nve.host.EventRingReader;
import dev.nve.host.FrameHost;
import dev.nve.host.KeySend;
import dev.nve.host.NativeRuntime;
import dev.nve.host.RuntimeSurface;
import dev.nve.host.SceneReader;
import dev.nve.host.SurfaceMeasure;
import dev.nve.host.generated.NveAbi;
import dev.nve.host.generated.NveRuntimeAbi;

import java.nio.ByteBuffer;
import java.util.concurrent.Executor;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * Reusable pure-Android {@link FrameLayout} surface hosting one {@link RuntimeSurface} through
 * native Android Views ({@link NveSceneRenderer}) with zero Jetpack Compose and zero AndroidX
 * dependencies.
 *
 * <p>Safe to construct programmatically with any {@link Context} (an {@code Activity},
 * {@code ContextWrapper} such as React Native's {@code ThemedReactContext}, or an
 * {@code Application} context) for embedding inside standalone Activities ({@code NveMainActivity}),
 * React Native Fabric {@code ViewManager}s, or NitroUI {@code NativeView} wrappers.
 *
 * <p>Supports Model A intrinsic sizing in {@link #onMeasure} via
 * {@code NVE_IFACE_LAYOUT::measure_surface}, binary {@code NveBinValue} prop updates via
 * {@link #setPropsBytes}, raw binary outbound event streaming via {@link #setOnEmittedEvent},
 * live {@code nve dev --pair} hot reload via {@link #pair}, and deterministic teardown via
 * {@link #destroy}.
 */
public final class NveAndroidViewSurface extends FrameLayout {
    /** Receives each outbound app event drained from {@code NVE_IFACE_COMPONENT::drain_emitted_events}. */
    @FunctionalInterface
    public interface EmittedEventListener {
        /**
         * @param eventName custom event name (empty string for non-custom events)
         * @param payloadBytes raw {@code NveBinValue} (or event arena) payload bytes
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
    private static final AtomicInteger NEXT_SURFACE_ID = new AtomicInteger(1);
    private static volatile boolean nativeLoaded;

    private final Handler main = new Handler(Looper.getMainLooper());
    private final int surfaceId;
    private final SurfaceBackend backend;
    private final NveSceneRenderer renderer;
    private final NveBackCloseRequest back;
    private final NveWindowInsetsBridge insetsBridge;
    private final KeySend keySend = new KeySend();
    private final EventRingReader eventRingReader = new EventRingReader();
    private final boolean[] propsChanged = new boolean[1];
    private final AtomicBoolean intrinsicLayoutPosted = new AtomicBoolean();
    private final Runnable intrinsicLayoutTask = this::runIntrinsicLayoutInvalidation;

    private EmittedEventListener emittedEventListener;
    private Runnable onIntrinsicSizeInvalidated;
    private int emittedDispatchDepth;
    private float density;
    private float lastDensity;
    private int lastWidthPx;
    private int lastHeightPx;
    private boolean destroyed;

    /** Creates an embeddable NVE surface view with an automatically assigned surface id. */
    public NveAndroidViewSurface(Context context) {
        this(context, NEXT_SURFACE_ID.getAndIncrement());
    }

    /** Creates an embeddable NVE surface view bound to an explicit {@code surfaceId}. */
    public NveAndroidViewSurface(Context context, int surfaceId) {
        this(context, surfaceId, createNativeBackend(context, surfaceId));
    }

    /** Test-injectable constructor avoiding native {@code System.loadLibrary} under Robolectric. */
    NveAndroidViewSurface(Context context, int surfaceId, SurfaceBackend backend) {
        super(context);
        this.surfaceId = surfaceId > 0 ? surfaceId : 1;
        this.backend = backend;
        this.density = readDensity(context);
        this.renderer = new NveSceneRenderer(context, this, density);
        this.back = new NveBackCloseRequest(context, (down, code, flags) -> sendKey(down, code, 0, flags));
        this.insetsBridge = new NveWindowInsetsBridge(this, density, (serviceId, eventId, payload) -> {
            if (!destroyed) backend.pushHostEvent(serviceId, eventId, payload);
        });
        backend.setFrameListener((scene, host) -> {
            renderer.apply(scene, host);
            if (isAttachedToWindow()) back.update(renderer.closeTarget());
        });
        backend.setTextMeasurer(new NveTextMeasurer());
        backend.setIntrinsicSizeInvalidatedListener(this::scheduleIntrinsicLayout);
    }

    private static SurfaceBackend createNativeBackend(Context context, int surfaceId) {
        ensureNativeLoaded();
        final float d = readDensity(context);
        final DisplayMetrics metrics = context.getResources().getDisplayMetrics();
        final float widthDp = metrics != null && metrics.widthPixels > 0 ? metrics.widthPixels / d : DEFAULT_WIDTH_DP;
        final float heightDp = metrics != null && metrics.heightPixels > 0 ? metrics.heightPixels / d : DEFAULT_HEIGHT_DP;
        final Handler handler = new Handler(Looper.getMainLooper());
        final Executor ownerThread = handler::post;
        final int id = surfaceId > 0 ? surfaceId : 1;
        return new RuntimeBackend(new RuntimeSurface(id, widthDp, heightDp, d, ownerThread));
    }

    private static void ensureNativeLoaded() {
        if (nativeLoaded) return;
        synchronized (NveAndroidViewSurface.class) {
            if (!nativeLoaded) {
                System.loadLibrary("nve_android_shell");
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

    /** Returns the underlying {@link RuntimeSurface}, or {@code null} when destroyed or test-backed. */
    public RuntimeSurface runtimeSurface() {
        return destroyed ? null : backend.runtimeSurface();
    }

    /** Loads an app {@code .so} exporting {@code nve_get_interface} and renders its initial frame on success. */
    public int attachApp(String libraryPath, boolean carryState) {
        if (destroyed) return NveRuntimeAbi.STATUS_INVALID_ARG;
        final int status = backend.attachApp(libraryPath, carryState);
        if (status == NveRuntimeAbi.STATUS_OK) backend.render();
        return status;
    }

    /**
     * Resolves {@code symbolName} ({@code null}/empty defaults to {@code "nve_get_interface"})
     * from {@code libraryPath} ({@code null}/empty searches already-loaded process libraries),
     * attaches it, and renders its initial frame on success.
     */
    public int attachAppSymbol(String libraryPath, String symbolName, boolean carryState) {
        if (destroyed) return NveRuntimeAbi.STATUS_INVALID_ARG;
        final int status = backend.attachAppSymbol(libraryPath, symbolName, carryState);
        if (status == NveRuntimeAbi.STATUS_OK) backend.render();
        return status;
    }

    /** Detaches any running local app from this surface. */
    public int detachApp() {
        if (destroyed) return NveRuntimeAbi.STATUS_INVALID_ARG;
        return backend.detachApp();
    }

    /** Connects to an {@code nve dev --pair} endpoint for live hot reload and renders on success. */
    public int pair(String uri, String token) {
        if (destroyed) return NveRuntimeAbi.STATUS_INVALID_ARG;
        final int status = backend.pair(uri, token);
        if (status == NveRuntimeAbi.STATUS_OK) backend.render();
        return status;
    }

    /** Disconnects any active pairing session. */
    public int unpair() {
        if (destroyed) return NveRuntimeAbi.STATUS_INVALID_ARG;
        return backend.unpair();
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
     * Forwards binary {@code NveBinValue} map bytes directly to {@code NVE_IFACE_COMPONENT::set_props}
     * (zero JSON / {@code ReadableMap} boxing) and renders when the app reports a change.
     */
    public boolean setPropsBytes(byte[] mapBytes) {
        if (destroyed) return false;
        propsChanged[0] = false;
        final int status = backend.setProps(mapBytes, propsChanged);
        if (status != NveRuntimeAbi.STATUS_OK) return false;
        if (propsChanged[0]) backend.render();
        return true;
    }

    /** Dispatches a named {@code nve.custom} event with optional raw {@code NveBinValue} payload bytes. */
    public int dispatchCustomEvent(String name, byte[] payload) {
        return dispatchCustomEvent(name, payload, 0);
    }

    /** Dispatches a named {@code nve.custom} event targeted at {@code nodeId}. */
    public int dispatchCustomEvent(String name, byte[] payload, int nodeId) {
        if (destroyed || name == null || name.isEmpty()) return NveRuntimeAbi.STATUS_INVALID_ARG;
        return backend.send(ring -> ring.custom(nodeId, NveSceneRenderer.now(), name, payload));
    }

    /**
     * Installs ({@code null} clears) the listener receiving outbound app events decoded from
     * {@code NVEV} v2 batches drained via {@code NVE_IFACE_COMPONENT::drain_emitted_events}.
     */
    public void setOnEmittedEvent(EmittedEventListener listener) {
        final boolean hadListener = emittedEventListener != null;
        emittedEventListener = listener;
        final boolean hasListener = listener != null;
        if (!destroyed && hadListener != hasListener) {
            backend.setEmittedEventConsumer(hasListener ? this::dispatchEmittedBatch : null);
        }
    }

    /** Manually drains pending outbound app events as a raw {@code NVEV} v2 byte array, or {@code null}. */
    public byte[] drainEmittedEvents() {
        return destroyed ? null : backend.drainEmittedEvents();
    }

    /** Installs ({@code null} clears) an optional callback fired on the UI thread after intrinsic size invalidates. */
    public void setOnIntrinsicSizeInvalidated(Runnable listener) {
        onIntrinsicSizeInvalidated = listener;
    }

    /** Measures the surface in logical dp via {@code NVE_IFACE_LAYOUT::measure_surface}. */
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
        if (NveBackCloseRequest.isCloseKey(code)) {
            return back.onCloseKey(event, renderer.closeTarget(), modifiers(event));
        }
        final int action = event.getAction();
        if (action == KeyEvent.ACTION_DOWN || action == KeyEvent.ACTION_UP) {
            sendKey(action == KeyEvent.ACTION_DOWN, code, event.getUnicodeChar(), modifiers(event));
        }
        return false;
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        if (handleKeyEvent(event)) return true;
        return super.dispatchKeyEvent(event);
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
        final float minW = wMode == MeasureSpec.EXACTLY ? wSize / density : 0f;
        final float maxW = wMode == MeasureSpec.UNSPECIFIED ? Float.POSITIVE_INFINITY : wSize / density;
        final float minH = hMode == MeasureSpec.EXACTLY ? hSize / density : 0f;
        final float maxH = hMode == MeasureSpec.UNSPECIFIED ? Float.POSITIVE_INFINITY : hSize / density;
        final int flags = NveRuntimeAbi.MEASURE_FLAG_DRY_RUN
                | (wMode == MeasureSpec.UNSPECIFIED && hMode == MeasureSpec.UNSPECIFIED
                ? NveRuntimeAbi.MEASURE_FLAG_IDEAL : 0);
        final SurfaceMeasure measured = backend.measureSurface(minW, minH, maxW, maxH, flags);
        if (measured == null || !Float.isFinite(measured.width) || !Float.isFinite(measured.height)) {
            super.onMeasure(widthMeasureSpec, heightMeasureSpec);
            return;
        }
        final int desiredW = (int) Math.ceil(Math.max(0f, measured.width) * density);
        final int desiredH = (int) Math.ceil(Math.max(0f, measured.height) * density);
        final int resolvedW = wMode == MeasureSpec.EXACTLY ? wSize : resolveSize(desiredW, widthMeasureSpec);
        final int resolvedH = hMode == MeasureSpec.EXACTLY ? hSize : resolveSize(desiredH, heightMeasureSpec);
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
        final DisplayMetrics metrics = getResources().getDisplayMetrics();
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
     * Direct-FFI leases, and clears window/back listeners. Idempotent.
     */
    public void destroy() {
        if (destroyed) return;
        destroyed = true;
        emittedEventListener = null;
        onIntrinsicSizeInvalidated = null;
        insetsBridge.detach();
        renderer.clear();
        back.close();
        backend.setEmittedEventConsumer(null);
        backend.setIntrinsicSizeInvalidatedListener(null);
        backend.setTextMeasurer(null);
        backend.close();
        main.removeCallbacksAndMessages(null);
        intrinsicLayoutPosted.set(false);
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

    private void dispatchEmittedBatch(byte[] nvevBatch) {
        final EmittedEventListener listener = emittedEventListener;
        if (destroyed || listener == null || nvevBatch == null || nvevBatch.length == 0) return;
        final EventRingReader reader = emittedDispatchDepth == 0 ? eventRingReader : new EventRingReader();
        emittedDispatchDepth++;
        try {
            try {
                reader.attach(nvevBatch);
            } catch (BinCodecException ignored) {
                return;
            }
            for (int i = 0; i < reader.count(); i++) {
                final long tableBits = reader.tableBits(i);
                final int flags = reader.flags(i);
                final boolean custom = tableBits == NveAbi.TABLE_CUSTOM.value()
                        && (flags & NveAbi.EVENT_FLAG_CUSTOM_NAMED) != 0;
                final String name = custom ? reader.customName(i) : "";
                final byte[] payload = custom ? reader.customData(i) : reader.bytes(i);
                listener.onEmittedEvent(name, payload);
            }
        } finally {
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
        final int kind = down ? NveAbi.INTERACTION_EVENT_KEY_DOWN : NveAbi.INTERACTION_EVENT_KEY_UP;
        final String key = AndroidKeys.key(code, unicodeChar);
        final String physical = AndroidKeys.code(code);
        keySend.send(backend, kind, renderer.nodeIdOf(findFocus()), NveSceneRenderer.now(), key, physical, flags, code);
    }

    private static int modifiers(KeyEvent e) {
        return (e.isMetaPressed() ? NveAbi.EVENT_FLAG_MOD_META : 0)
                | (e.isCtrlPressed() ? NveAbi.EVENT_FLAG_MOD_CTRL : 0)
                | (e.isAltPressed() ? NveAbi.EVENT_FLAG_MOD_ALT : 0)
                | (e.isShiftPressed() ? NveAbi.EVENT_FLAG_MOD_SHIFT : 0)
                | (e.getRepeatCount() > 0 ? NveAbi.EVENT_FLAG_MOD_REPEAT : 0);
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
        @Override public ByteBuffer resource(int id) { return surface.resource(id); }
        @Override public dev.nve.host.Key64 resourceKind() { return surface.resourceKind(); }
        @Override public void close() { surface.close(); }
    }
}
