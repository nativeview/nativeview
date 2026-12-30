package io.github.nativeview.android;

import android.content.Context;
import android.content.res.Configuration;
import android.os.Handler;
import android.os.Looper;
import android.util.DisplayMetrics;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.inputmethod.BaseInputConnection;
import android.widget.EditText;
import android.view.ViewConfiguration;
import android.widget.FrameLayout;

import io.github.nativeview.android.internal.*;
import io.github.nativeview.host.AndroidKeys;
import io.github.nativeview.host.BinCodecException;
import io.github.nativeview.host.EventRingReader;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.KeySend;
import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.RuntimeSurface;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SlotRegistry;
import io.github.nativeview.host.SurfaceMeasure;
import io.github.nativeview.host.WindowEvents;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;

import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.BooleanSupplier;

/**
 * Pure-Android {@link FrameLayout} hosting one {@link RuntimeSurface} via native Android Views
 * ({@link NvSceneRenderer}) with zero Jetpack Compose or AndroidX dependencies. Safe with any
 * {@link Context} (standalone Activity, React Native Fabric, or NitroUI {@code NativeView}),
 * supporting Model A intrinsic sizing, binary {@code NvBinValue} props/events, live {@code --pair}
 * hot reload, and deterministic teardown via {@link #destroy}.
 */
public final class NvAndroidViewSurface extends FrameLayout implements NvTapFocus.Surface {
    /** Receives each outbound app event drained from {@code NV_IFACE_COMPONENT::drain_emitted_events}. */
    @FunctionalInterface
    public interface EmittedEventListener {
        /**
         * @param eventName custom event name (empty string for non-custom events)
         * @param payloadBytes raw {@code NvBinValue} (or event arena) payload bytes
         */
        void onEmittedEvent(String eventName, byte[] payloadBytes);
    }

    /** Clamped to {@link View#MEASURED_SIZE_MASK} (24-bit measured size, also safely within 30-bit MeasureSpec). */
    private static final int MAX_MEASURE_PX = MEASURED_SIZE_MASK;
    private static final AtomicInteger NEXT_SURFACE_ID = new AtomicInteger(1);

    private final Handler main;
    private final int surfaceId;
    private final SurfaceBackend backend;
    private final NvSceneRenderer renderer;
    private final NvTextMeasurer textMeasurer = new NvTextMeasurer();
    private final LeafMeasure.Input leafMeasureScratch = new LeafMeasure.Input();
    private final NvBackCloseRequest back;
    private final NvWindowInsetsBridge insetsBridge;
    private final SlotRegistry.Subscription hostBinding;
    private final NvReducedMotionObserver reducedMotionObserver;
    private final NvWindowAppearance appearance;
    private final KeySend keySend = new KeySend();
    private final NvTapFocus tapFocus = new NvTapFocus();
    private final EventRingReader eventRingReader = new EventRingReader();
    private final boolean[] propsChanged = new boolean[1];
    private final float[] measureOut = new float[4];
    private final int[] focusTargetOut = new int[1];
    private final int[] focusFlagsOut = new int[1];
    private final int[] keyDispositionOut = new int[1];
    private final AtomicBoolean intrinsicLayoutPosted = new AtomicBoolean();
    private final Runnable intrinsicLayoutTask = this::runIntrinsicLayoutInvalidation;

    private EmittedEventListener emittedEventListener;
    private Runnable onIntrinsicSizeInvalidated;
    private KeyEvent activeActivityKeyEvent;
    private KeyEvent lastKeyRef;
    private long lastKeyDownTime, lastKeyEventTime;
    private int lastKeyAction, lastKeyCode, lastKeyRepeat;
    private boolean hasLastKey, lastKeyConsumed;
    private boolean forwardingUnhandledCloseKey;
    private int emittedDispatchDepth;
    private float density;
    private float lastDensity;
    private float fontScale;
    private int lastOrientation;
    private int lastWidthPx;
    private int lastHeightPx;
    private boolean destroyed;

    public NvAndroidViewSurface(Context context) { this(context, NEXT_SURFACE_ID.getAndIncrement()); }
    public NvAndroidViewSurface(Context context, int surfaceId) { this(context, surfaceId, new NvAndroidComponentRegistry()); }
    public NvAndroidViewSurface(Context context, int surfaceId, NvAndroidComponentRegistry components) {
        this(context, surfaceId, new Handler(Looper.getMainLooper()), components);
    }
    private NvAndroidViewSurface(Context context, int surfaceId, Handler mainHandler, NvAndroidComponentRegistry components) {
        this(context, surfaceId, mainHandler, RuntimeSurfaceBackend.createNative(context, surfaceId, mainHandler), components);
    }
    NvAndroidViewSurface(Context context, int surfaceId, SurfaceBackend backend) {
        this(context, surfaceId, new Handler(Looper.getMainLooper()), backend, new NvAndroidComponentRegistry());
    }

    private NvAndroidViewSurface(
            Context context, int surfaceId, Handler mainHandler,
            SurfaceBackend backend, NvAndroidComponentRegistry components) {
        super(context);
        this.main = mainHandler;
        this.surfaceId = surfaceId > 0 ? surfaceId : 1;
        this.backend = backend;
        this.density = RuntimeSurfaceBackend.readDensity(context);
        this.fontScale = RuntimeSurfaceBackend.readFontScale(context);
        this.lastOrientation = getResources().getConfiguration().orientation;
        this.renderer = new NvSceneRenderer(context, this, density, components);
        this.textMeasurer.setDensity(density);
        this.textMeasurer.setFontScale(fontScale);
        this.renderer.setFontScale(fontScale);
        this.renderer.setTextMeasurer(textMeasurer);
        this.back = new NvBackCloseRequest(context, (down, code, flags) -> sendKeyEx(down, code, 0, flags));
        this.back.setPredictiveBackListener(renderer.predictiveBackListener());
        final WindowEvents.Sink hostEvents = (sid, eid, payload) -> { if (!destroyed) backend.pushHostEvent(sid, eid, payload); };
        this.insetsBridge = new NvWindowInsetsBridge(this, density, hostEvents);
        this.appearance = new NvWindowAppearance((sid, eid, payload) -> {
            if (eid == NvAbi.EVENT_WINDOW_COLOR_SCHEME) renderer.invalidateAppearance();
            hostEvents.push(sid, eid, payload);
        }, backend::render);
        appearance.sync(context, getResources().getConfiguration());
        this.reducedMotionObserver = new NvReducedMotionObserver(context, mainHandler, reduced -> {
            if (!destroyed) {
                renderer.setReducedMotion(reduced);
                backend.setReducedMotion(reduced);
            }
        });
        backend.setFrameListener(new SurfaceBackend.FrameListener() {
            @Override public boolean needsFrame() { return renderer.needsFrame(); }
            @Override public void onFrame(SceneReader scene, FrameHost host) {
                if (destroyed) return;
                renderer.apply(scene, host);
                if (!destroyed && isAttachedToWindow()) back.update(renderer.closeTarget(), renderer.hasBackHandler());
            }
            @Override public void afterFrame(FrameHost host) { if (!destroyed) renderer.afterFrame(host); }
        });
        backend.setTextMeasurer(textMeasurer);
        this.hostBinding = NvComponentSync.bindHost(renderer.components(), backend, hostEvents, getContext(), renderer, textMeasurer, leafMeasureScratch);
        final ViewConfiguration vc = ViewConfiguration.get(context);
        // Android ScrollView/HorizontalScrollView uses integer-truncated `abs(delta) > mTouchSlop`,
        // while core's ScrollDrag uses float `dist >= touchSlop`. Add 2px so native ScrollViews
        // always intercept scroll drags on their axis before core's ScrollDrag cancels them.
        backend.setGestureSettings((vc.getScaledTouchSlop() + 2f) / density, 0f,
                ViewConfiguration.getLongPressTimeout(), ViewConfiguration.getDoubleTapTimeout(),
                vc.getScaledMinimumFlingVelocity() / density);
        reducedMotionObserver.sync();
        backend.setIntrinsicSizeInvalidatedListener(this::scheduleIntrinsicLayout);
        backend.attachFrameRateTarget(this);
    }

    /** Enables or disables {@code FLAG_SECURE} on the hosting Activity window. */
    public void setPrivacyScreenEnabled(boolean enabled) { NvPrivacyScreen.setPrivacyScreenEnabled(NvViewStyle.findActivity(getContext()), enabled); }
    /** Re-propagates fresh or cached system-bar safe-area insets to the runtime surface. */
    public void repropagateWindowInsets() { if (!destroyed) insetsBridge.repropagate(); }
    public int getSurfaceId() { return surfaceId; }
    public boolean isDestroyed() { return destroyed; }
    /** Registers a pluggable {@link NvAndroidComponent} on this surface's renderer. */
    public void registerComponent(NvAndroidComponent component) {
        renderer.registerComponent(component);
        if (!destroyed) NvComponentSync.bindLeafMeasurer(component, backend, getContext(), renderer, textMeasurer, leafMeasureScratch);
    }
    /** Returns the underlying {@link RuntimeSurface}, or {@code null} when destroyed or test-backed. */
    public RuntimeSurface runtimeSurface() { return destroyed ? null : backend.runtimeSurface(); }

    /** Loads an app {@code .so} exporting {@code nv_get_interface} and renders its initial frame on success. */
    public int attachApp(String libraryPath, boolean carryState) {
        return destroyed ? NvRuntimeAbi.STATUS_INVALID_ARG : finishStart(backend.attachApp(libraryPath, carryState));
    }

    private int finishStart(int status) {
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
        return finishStart(backend.attachAppSymbol(libraryPath, symbolName, carryState));
    }

    /** Detaches any running local app from this surface and clears stale Views and Back hooks. */
    public int detachApp() {
        if (destroyed) return NvRuntimeAbi.STATUS_INVALID_ARG;
        final int status = backend.detachApp();
        if (status == NvRuntimeAbi.STATUS_OK) { renderer.clear(); back.close(); }
        return status;
    }

    /** Connects to an {@code nv dev --pair} endpoint for live hot reload and renders on success. */
    public int pair(String uri, String token) {
        return destroyed ? NvRuntimeAbi.STATUS_INVALID_ARG : finishStart(backend.pair(uri, token));
    }

    /** Disconnects any active pairing session and clears stale Views and Back hooks. */
    public int unpair() {
        if (destroyed) return NvRuntimeAbi.STATUS_INVALID_ARG;
        final int status = backend.unpair();
        if (status == NvRuntimeAbi.STATUS_OK) { renderer.clear(); back.close(); }
        return status;
    }

    public boolean isPaired() { return !destroyed && backend.isPaired(); }
    public String lastError() { return destroyed ? "" : backend.lastError(); }
    public boolean render() { return !destroyed && backend.render(); }

    /**
     * Broadcasts an {@code NvAbi.MEMORY_PRESSURE_*} signal to both the Rust runtime's
     * {@code MemoryPressureHub} and every registered Android component.
     */
    public int notifyMemoryPressure(int level) {
        if (destroyed) return NvRuntimeAbi.STATUS_INVALID_ARG;
        final int status = backend.notifyMemoryPressure(level);
        if (level >= NvAbi.MEMORY_PRESSURE_MODERATE && level <= NvAbi.MEMORY_PRESSURE_CRITICAL) {
            if (Looper.myLooper() == Looper.getMainLooper()) applyMemoryPressureOnMain(level);
            else main.post(() -> applyMemoryPressureOnMain(level));
        }
        return status;
    }

    private void applyMemoryPressureOnMain(int level) {
        if (destroyed) return;
        textMeasurer.clearCache();
        renderer.invalidateTextLayouts();
        renderer.clearShadowMaskCache();
        renderer.prealloc().onMemoryPressure(level);
        renderer.components().notifyMemoryPressure(level);
    }

    /** Resumes idle view preallocation after backgrounding or memory pressure has cleared. */
    public void resumePreallocAfterMemoryPressure() { if (!destroyed) renderer.prealloc().resumeAfterMemoryPressure(); }

    /** Flushes stale text caches and triggers live re-measure/re-render after an OS font-scale change. */
    public void onFontScaleChanged(float nextFontScale) {
        if (destroyed || !Float.isFinite(nextFontScale) || nextFontScale <= 0f
                || Math.abs(nextFontScale - fontScale) <= 1e-4f) {
            return;
        }
        fontScale = nextFontScale;
        textMeasurer.setFontScale(fontScale);
        renderer.setFontScale(fontScale);
        renderer.prealloc().onConfigChanged(this, getContext());
        backend.setTextMeasurer(textMeasurer);
        for (NvAndroidComponent comp : renderer.components().allComponents()) {
            NvComponentSync.bindLeafMeasurer(comp, backend, getContext(), renderer, textMeasurer, leafMeasureScratch);
        }
        requestLayout();
        backend.render();
    }

    /** Maps an Android {@code ComponentCallbacks2.TRIM_MEMORY_*} level and forwards it via {@link #notifyMemoryPressure}. */
    public int onTrimMemory(int androidTrimLevel) {
        final int mapped = RuntimeSurface.mapTrimMemoryLevel(androidTrimLevel);
        return mapped != 0 ? notifyMemoryPressure(mapped) : NvRuntimeAbi.STATUS_OK;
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
    public int dispatchCustomEvent(String name, byte[] payload) { return dispatchCustomEvent(name, payload, 0); }
    public int dispatchCustomEvent(String name, byte[] payload, int nodeId) {
        if (destroyed || name == null || name.isEmpty()) return NvRuntimeAbi.STATUS_INVALID_ARG;
        return backend.send(ring -> ring.custom(nodeId, NvSceneRenderer.now(), name, payload));
    }
    public void setOnEmittedEvent(EmittedEventListener listener) {
        final boolean hadListener = emittedEventListener != null;
        emittedEventListener = listener;
        final boolean hasListener = listener != null;
        if (!destroyed && hadListener != hasListener) {
            backend.setEmittedEventConsumer(hasListener ? this::dispatchEmittedBatch : null);
        }
    }
    public byte[] drainEmittedEvents() { return destroyed ? null : backend.drainEmittedEvents(); }
    public void setOnIntrinsicSizeInvalidated(Runnable listener) { onIntrinsicSizeInvalidated = listener; }
    public SurfaceMeasure measureSurface(float minW, float minH, float maxW, float maxH, int flags) {
        return destroyed ? null : backend.measureSurface(minW, minH, maxW, maxH, flags);
    }
    /** Zero-alloc measure writing {@code [w, h, firstBaseline, lastBaseline]} into {@code outMeasure[0..4)}. */
    public int measureSurface(float minW, float minH, float maxW, float maxH, int flags, float[] outMeasure) {
        return destroyed ? NvRuntimeAbi.STATUS_INVALID_ARG : backend.measureSurface(minW, minH, maxW, maxH, flags, outMeasure);
    }
    public View findNativeViewForNodeId(int nodeId) { return renderer.viewOf(nodeId); }
    /** While {@code hosted}, a component shows the node's view in a window of its own: it is neither parented nor placed here. */
    public void setHostedElsewhere(int nodeId, boolean hosted) { renderer.setHostedElsewhere(nodeId, hosted); }
    /** The node {@code view} is the native view of, or 0. */
    public int nodeIdForNativeView(View view) {
        final NvViewNode n = renderer.nodeOfView(view);
        return n == null ? 0 : n.id;
    }
    NvSceneRenderer renderer() { return renderer; }
    NvTextMeasurer textMeasurer() { return textMeasurer; }

    private boolean matchesLastKey(KeyEvent e) {
        return hasLastKey && e != null && (e == lastKeyRef || ((e.getDownTime() != 0L || e.getEventTime() != 0L)
                && e.getDownTime() == lastKeyDownTime && e.getEventTime() == lastKeyEventTime
                && e.getAction() == lastKeyAction && e.getKeyCode() == lastKeyCode && e.getRepeatCount() == lastKeyRepeat));
    }
    private void recordLastKey(KeyEvent e, boolean consumed) {
        lastKeyRef = e; lastKeyDownTime = e.getDownTime(); lastKeyEventTime = e.getEventTime();
        lastKeyAction = e.getAction(); lastKeyCode = e.getKeyCode(); lastKeyRepeat = e.getRepeatCount();
        lastKeyConsumed = consumed; hasLastKey = true;
    }
    public boolean dispatchTextKey(KeyEvent event, boolean composing) { return !destroyed && event != null && handleKeyEventCore(event, true, composing); }
    public boolean handleKeyEvent(KeyEvent event) {
        if (destroyed || event == null) return false;
        final View focused = findFocus();
        final boolean inText = focused instanceof EditText, composing = inText && ((EditText) focused).getText() != null && BaseInputConnection.getComposingSpanStart(((EditText) focused).getText()) >= 0;
        return handleKeyEventCore(event, inText, composing);
    }
    private boolean handleKeyEventCore(KeyEvent event, boolean inText, boolean composing) {
        if (matchesLastKey(event)) return lastKeyConsumed;
        final int code = event.getKeyCode(), action = event.getAction();
        if (NvBackCloseRequest.isCloseKey(code)) {
            final boolean handled = back.onCloseKey(event, renderer.closeTarget(), modifiers(event));
            recordLastKey(event, handled); return handled;
        }
        boolean consumed = false;
        if (action == KeyEvent.ACTION_DOWN || action == KeyEvent.ACTION_UP) {
            final int flags = modifiers(event) | (inText ? NvAbi.EVENT_FLAG_IN_TEXT_INPUT : 0) | (composing ? NvAbi.EVENT_FLAG_COMPOSING : 0);
            final int disp = sendKeyDisposition(action == KeyEvent.ACTION_DOWN, code, event.getUnicodeChar(), flags);
            if (destroyed) return false;
            if (action == KeyEvent.ACTION_DOWN && !composing && (disp & NvRuntimeAbi.INPUT_DISPOSITION_MASK) == NvRuntimeAbi.INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT) consumed = true;
            else if (!composing && action == KeyEvent.ACTION_DOWN && NvControlViews.isPasteKey(code, event.isCtrlPressed(), event.isAltPressed(), event.isMetaPressed()) && dispatchClipboardPaste(flags)) consumed = true;
        }
        if (!consumed && !composing && action == KeyEvent.ACTION_DOWN && code == KeyEvent.KEYCODE_TAB && !event.isCtrlPressed() && !event.isAltPressed() && !event.isMetaPressed()) consumed = handleTabFocus(event.isShiftPressed());
        recordLastKey(event, consumed);
        return consumed;
    }

    private boolean handleTabFocus(boolean reverse) {
        final int cur = renderer.focusedNodeId(findFocus()), dir = reverse ? NvRuntimeAbi.FOCUS_DIR_PREV : NvRuntimeAbi.FOCUS_DIR_NEXT;
        final int flags = NvRuntimeAbi.FOCUS_TRAVERSE_NO_WRAP | NvRuntimeAbi.FOCUS_TRAVERSE_SCROLL_INTO_VIEW;
        focusTargetOut[0] = 0; focusFlagsOut[0] = 0;
        if (backend.focusTraverse(cur, dir, flags, focusTargetOut, focusFlagsOut) != NvRuntimeAbi.STATUS_OK) return false;
        if ((focusFlagsOut[0] & NvRuntimeAbi.FOCUS_TRAVERSE_OUT_SCROLLED) != 0) { backend.render(); if (destroyed) return false; }
        final int target = focusTargetOut[0];
        final boolean trapped = (focusFlagsOut[0] & NvRuntimeAbi.FOCUS_TRAVERSE_OUT_TRAPPED) != 0;
        if (target == 0) { if (!trapped) renderer.clearVirtualFocus(backend); return trapped; }
        return renderer.focusNode(target, backend) || trapped;
    }

    /** Routes an Activity-level {@code dispatchKeyEvent} without duplicating {@link #dispatchKeyEvent} / {@link #handleBackPressed}. */
    public boolean dispatchActivityKeyEvent(KeyEvent event, BooleanSupplier superDispatch) {
        if (event == null) return superDispatch.getAsBoolean();
        if (handleKeyEvent(event)) { if (matchesLastKey(event)) { hasLastKey = false; lastKeyRef = null; } return true; }
        final KeyEvent prev = activeActivityKeyEvent; final boolean prevBack = forwardingUnhandledCloseKey;
        activeActivityKeyEvent = event; forwardingUnhandledCloseKey = NvBackCloseRequest.isCloseKey(event.getKeyCode());
        try { return superDispatch.getAsBoolean(); } finally {
            if (matchesLastKey(event)) { hasLastKey = false; lastKeyRef = null; }
            activeActivityKeyEvent = prev; forwardingUnhandledCloseKey = prevBack;
        }
    }

    /** Forwards a direct {@code Activity.onBackPressed()} call; returns {@code true} when consumed. */
    public boolean handleBackPressed() { return !destroyed && !forwardingUnhandledCloseKey && back.onBackPressed(renderer.closeTarget()); }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        if (event != null && event != activeActivityKeyEvent && handleKeyEvent(event)) {
            if (matchesLastKey(event)) { hasLastKey = false; lastKeyRef = null; }
            return true;
        }
        try { return super.dispatchKeyEvent(event); }
        finally { if (matchesLastKey(event)) { hasLastKey = false; lastKeyRef = null; } }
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
        final int desiredW = Math.max(getSuggestedMinimumWidth(), clampMeasurePx((double) Math.max(0f, measureOut[0]) * density + padX));
        final int desiredH = Math.max(getSuggestedMinimumHeight(), clampMeasurePx((double) Math.max(0f, measureOut[1]) * density + padY));
        final int resolvedW = wMode == MeasureSpec.EXACTLY ? wSize : Math.min(MAX_MEASURE_PX, resolveSize(desiredW, widthMeasureSpec));
        final int resolvedH = hMode == MeasureSpec.EXACTLY ? hSize : Math.min(MAX_MEASURE_PX, resolveSize(desiredH, heightMeasureSpec));
        super.onMeasure(MeasureSpec.makeMeasureSpec(resolvedW, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(resolvedH, MeasureSpec.EXACTLY));
        setMeasuredDimension(resolvedW, resolvedH);
    }

    @Override
    protected void onSizeChanged(int w, int h, int oldw, int oldh) {
        super.onSizeChanged(w, h, oldw, oldh);
        updateViewport(w, h, true);
    }

    @Override
    protected void onConfigurationChanged(Configuration newConfig) {
        super.onConfigurationChanged(newConfig);
        if (destroyed) return;
        final boolean traitsChanged = appearance.sync(getContext(), newConfig);
        final DisplayMetrics metrics = getResources() != null ? getResources().getDisplayMetrics() : null;
        final float nextDensity = (newConfig != null && newConfig.densityDpi > 0)
                ? (newConfig.densityDpi / (float) DisplayMetrics.DENSITY_DEFAULT)
                : RuntimeSurfaceBackend.readDensity(getContext());
        final boolean densityChanged =
                Float.isFinite(nextDensity) && nextDensity > 0f && Math.abs(nextDensity - density) > 1e-4f;
        if (densityChanged) {
            density = nextDensity;
            textMeasurer.setDensity(density);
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
        if (newConfig != null && newConfig.orientation != lastOrientation) {
            lastOrientation = newConfig.orientation;
            insetsBridge.invalidateSafeAreaCache();
        }
        renderer.prealloc().onConfigChanged(this, getContext());
        renderer.reapplySystemBars();
        insetsBridge.repropagate();
        final float nextFontScale = (newConfig != null && Float.isFinite(newConfig.fontScale) && newConfig.fontScale > 0f)
                ? newConfig.fontScale : RuntimeSurfaceBackend.readFontScale(getContext());
        if (Math.abs(nextFontScale - fontScale) > 1e-4f) onFontScaleChanged(nextFontScale);
        else if (densityChanged || traitsChanged) backend.render();
    }

    @Override
    protected void onWindowVisibilityChanged(int visibility) {
        super.onWindowVisibilityChanged(visibility);
        if (!destroyed) {
            renderer.prealloc().onWindowVisibilityChanged(visibility);
            if (visibility == View.VISIBLE) insetsBridge.repropagate();
        }
    }

    @Override
    public void onWindowFocusChanged(boolean hasWindowFocus) {
        super.onWindowFocusChanged(hasWindowFocus);
        if (hasWindowFocus && !destroyed) insetsBridge.repropagate();
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        if (destroyed) return;
        appearance.attach(getContext(), getResources().getConfiguration());
        insetsBridge.attach();
        reducedMotionObserver.register();
        renderer.prealloc().onAttach(this, getContext());
        renderer.reapplySystemBars();
        back.update(renderer.closeTarget(), renderer.hasBackHandler());
        if (getWidth() > 0 && getHeight() > 0) updateViewport(getWidth(), getHeight(), false);
    }

    @Override
    protected void onDetachedFromWindow() {
        renderer.clearRawPointerRelease();
        appearance.detach();
        insetsBridge.detach();
        reducedMotionObserver.unregister();
        renderer.prealloc().onDetach();
        back.close();
        backend.cancelPendingTicks();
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
            hostBinding.close();
            appearance.detach();
            insetsBridge.detach();
            reducedMotionObserver.unregister();
            renderer.prealloc().destroy();
            renderer.clear();
            back.close();
            main.removeCallbacksAndMessages(null);
            intrinsicLayoutPosted.set(false);
        }
    }

    private void updateViewport(int widthPx, int heightPx, boolean fromSizeChanged) {
        if (destroyed || widthPx <= 0 || heightPx <= 0
                || (widthPx == lastWidthPx && heightPx == lastHeightPx && density == lastDensity)) {
            return;
        }
        lastWidthPx = widthPx;
        lastHeightPx = heightPx;
        lastDensity = density;
        backend.setViewport(widthPx / density, heightPx / density, density);
        backend.render();
        if (fromSizeChanged || isInLayout()) post(() -> { if (!destroyed) { NvViewStyle.forceLayoutSubtree(this); requestLayout(); } });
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

    private void scheduleIntrinsicLayout() { if (!destroyed && intrinsicLayoutPosted.compareAndSet(false, true)) main.post(intrinsicLayoutTask); }
    private void runIntrinsicLayoutInvalidation() {
        intrinsicLayoutPosted.set(false);
        if (destroyed) return;
        requestLayout();
        if (onIntrinsicSizeInvalidated != null) onIntrinsicSizeInvalidated.run();
    }

    private boolean finishRawTouch(int raw, MotionEvent ev, boolean childHandled) {
        try {
            if (raw == NvOverlayLayer.RAW_CANCEL_CHILDREN) {
                final MotionEvent c = MotionEvent.obtain(ev); c.setAction(MotionEvent.ACTION_CANCEL);
                super.dispatchTouchEvent(c); c.recycle(); return true;
            }
            return raw == NvOverlayLayer.RAW_SWALLOW || childHandled;
        } finally { if (!destroyed) renderer.finishRawTouchDispatch(isAttachedToWindow()); }
    }

    @Override public NvTapFocus tapFocus() { return tapFocus; }

    @Override
    public boolean dispatchTouchEvent(MotionEvent ev) {
        if (!destroyed) tapFocus.before(ev);
        if (!destroyed && ev.getActionMasked() == MotionEvent.ACTION_MOVE && renderer.canDeferRawMoveToNativeScroll()) {
            renderer.beginNativeScrollProbe();
            final boolean childHandled = super.dispatchTouchEvent(ev);
            if (renderer.consumeNativeScrollClaimed(ev)) { renderer.finishRawTouchDispatch(isAttachedToWindow()); return childHandled; }
            return finishRawTouch(renderer.dispatchRawTouch(ev), ev, childHandled);
        }
        final int raw = destroyed ? 0 : renderer.dispatchRawTouch(ev);
        return finishRawTouch(raw, ev, raw != NvOverlayLayer.RAW_SWALLOW && raw != NvOverlayLayer.RAW_CANCEL_CHILDREN && super.dispatchTouchEvent(ev));
    }

    @Override
    public boolean dispatchGenericMotionEvent(MotionEvent ev) {
        if (!destroyed) renderer.dispatchRawGenericMotion(ev);
        return super.dispatchGenericMotionEvent(ev);
    }

    /** Dispatches {@code InteractionEvent::Paste} from the Android clipboard; returns {@code true} iff prevented. */
    public boolean dispatchClipboardPaste(int flags) {
        if (destroyed) return false;
        final int focused = renderer.focusedNodeId(findFocus());
        final int modal = renderer.topmostModal();
        final int target = focused != 0 ? focused : (modal != 0 ? modal : 1);
        final String[] clip = new String[2];
        NvControlViews.readClipboardPaste(getContext(), clip);
        keyDispositionOut[0] = NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH;
        keySend.sendPasteEx(backend, target, NvSceneRenderer.now(), clip[0], clip[1], flags, keyDispositionOut);
        return (keyDispositionOut[0] & NvRuntimeAbi.INPUT_DISPOSITION_MASK) == NvRuntimeAbi.INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT;
    }
    private int sendKeyDisposition(boolean down, int code, int unicodeChar, int flags) {
        if (destroyed) return NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH;
        final int focused = renderer.focusedNodeId(findFocus()), kf = flags | (down && (flags & (NvAbi.EVENT_FLAG_COMPOSING | NvAbi.EVENT_FLAG_IN_TEXT_INPUT)) == 0 && renderer.isInteractiveActivationNode(focused) ? NvAbi.EVENT_FLAG_IN_INTERACTIVE_CONTROL : 0);
        keyDispositionOut[0] = NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH;
        keySend.sendEx(backend, down ? NvAbi.INTERACTION_EVENT_KEY_DOWN : NvAbi.INTERACTION_EVENT_KEY_UP, focused, NvSceneRenderer.now(), AndroidKeys.key(code, unicodeChar), AndroidKeys.code(code), kf, code, keyDispositionOut);
        return keyDispositionOut[0];
    }
    private boolean sendKeyEx(boolean down, int code, int unicodeChar, int flags) {
        return (sendKeyDisposition(down, code, unicodeChar, flags) & NvRuntimeAbi.INPUT_DISPOSITION_MASK) != NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH;
    }
    private static int modifiers(KeyEvent e) {
        return (e.isMetaPressed() ? NvAbi.EVENT_FLAG_MOD_META : 0) | (e.isCtrlPressed() ? NvAbi.EVENT_FLAG_MOD_CTRL : 0) | (e.isAltPressed() ? NvAbi.EVENT_FLAG_MOD_ALT : 0) | (e.isShiftPressed() ? NvAbi.EVENT_FLAG_MOD_SHIFT : 0) | (e.getRepeatCount() > 0 ? NvAbi.EVENT_FLAG_MOD_REPEAT : 0);
    }
}
