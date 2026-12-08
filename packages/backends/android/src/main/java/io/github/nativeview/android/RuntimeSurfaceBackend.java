package io.github.nativeview.android;

import android.content.Context;
import android.os.Handler;
import android.util.DisplayMetrics;
import android.view.View;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.RuntimeSurface;
import io.github.nativeview.host.SurfaceMeasure;
import java.nio.ByteBuffer;
import java.util.concurrent.Executor;

/** Production {@link NvAndroidViewSurface.SurfaceBackend} backed directly by {@link RuntimeSurface}. */
final class RuntimeSurfaceBackend implements NvAndroidViewSurface.SurfaceBackend {
    private static final float DEFAULT_WIDTH_DP = 412f;
    private static final float DEFAULT_HEIGHT_DP = 915f;
    private static volatile boolean nativeLoaded;

    private final RuntimeSurface surface;
    private final NvAndroidFrameScheduler scheduler;

    RuntimeSurfaceBackend(RuntimeSurface surface) { this(surface, null); }

    private RuntimeSurfaceBackend(RuntimeSurface surface, NvAndroidFrameScheduler scheduler) {
        this.surface = surface;
        this.scheduler = scheduler;
    }

    static NvAndroidViewSurface.SurfaceBackend createNative(Context context, int surfaceId, Handler mainHandler) {
        ensureNativeLoaded();
        final float d = readDensity(context);
        final DisplayMetrics metrics = context != null && context.getResources() != null
                ? context.getResources().getDisplayMetrics() : null;
        final float widthDp = metrics != null && metrics.widthPixels > 0 ? metrics.widthPixels / d : DEFAULT_WIDTH_DP;
        final float heightDp = metrics != null && metrics.heightPixels > 0 ? metrics.heightPixels / d : DEFAULT_HEIGHT_DP;
        final Executor ownerThread = mainHandler::post;
        final int id = surfaceId > 0 ? surfaceId : 1;
        final NvAndroidFrameScheduler scheduler = new NvAndroidFrameScheduler(mainHandler, context);
        return new RuntimeSurfaceBackend(new RuntimeSurface(id, widthDp, heightDp, d, ownerThread, scheduler), scheduler);
    }

    private static void ensureNativeLoaded() {
        if (nativeLoaded) return;
        synchronized (RuntimeSurfaceBackend.class) {
            if (!nativeLoaded) {
                System.loadLibrary("nv_android_shell");
                nativeLoaded = true;
            }
        }
    }

    static float readDensity(Context context) {
        final DisplayMetrics metrics = context != null && context.getResources() != null
                ? context.getResources().getDisplayMetrics() : null;
        final float d = metrics != null ? metrics.density : 1f;
        return Float.isFinite(d) && d > 0f ? d : 1f;
    }

    static float readFontScale(Context context) {
        final android.content.res.Configuration cfg = context != null && context.getResources() != null
                ? context.getResources().getConfiguration() : null;
        final float fs = cfg != null ? cfg.fontScale : 1f;
        return Float.isFinite(fs) && fs > 0f ? fs : 1f;
    }

    @Override
    public void setFrameListener(FrameListener l) {
        surface.setFrameConsumer(l == null ? null : new RuntimeSurface.FrameConsumer() {
            @Override public void onFrame(io.github.nativeview.host.SceneReader s, RuntimeSurface sf) { l.onFrame(s, sf); }
            @Override public void afterFrame(RuntimeSurface sf) { l.afterFrame(sf); }
        });
    }
    @Override public void setEmittedEventConsumer(RuntimeSurface.EmittedEventConsumer c) { surface.setEmittedEventConsumer(c); }
    @Override public int attachApp(String p, boolean carry) { return surface.attachApp(p, carry); }
    @Override public int attachAppSymbol(String p, String s, boolean carry) { return surface.attachAppSymbol(p, s, carry); }
    @Override public int detachApp() { return surface.detachApp(); }
    @Override public int pair(String uri, String token) { return surface.pair(uri, token); }
    @Override public int unpair() { return surface.unpair(); }
    @Override public boolean isPaired() { return surface.isPaired(); }
    @Override public int setViewport(float w, float h, float d) { return surface.setViewport(w, h, d); }
    @Override public int setTextMeasurer(NativeRuntime.TextMeasurer m) { return surface.setTextMeasurer(m); }
    @Override public int setLeafMeasurer(io.github.nativeview.host.Key64 k, NativeRuntime.LeafMeasurer m) { return surface.setLeafMeasurer(k, m); }
    @Override public int setProps(byte[] map, boolean[] changed) { return surface.setProps(map, changed); }
    @Override public byte[] drainEmittedEvents() { return surface.drainEmittedEvents(); }
    @Override public int measureSurface(float minW, float minH, float maxW, float maxH, int f, float[] out) { return surface.measureSurface(minW, minH, maxW, maxH, f, out); }
    @Override public SurfaceMeasure measureSurface(float minW, float minH, float maxW, float maxH, int f) { return surface.measureSurface(minW, minH, maxW, maxH, f); }
    @Override public int setIntrinsicSizeInvalidatedListener(Runnable l) { return surface.setIntrinsicSizeInvalidatedListener(l); }
    @Override public int pushHostEvent(int sid, int eid, byte[] pay) { return surface.hostIngress().pushHostEvent(sid, eid, pay); }
    @Override public int notifyMemoryPressure(int level) { return surface.notifyMemoryPressure(level); }
    @Override public boolean render() { return surface.render(); }
    @Override public void cancelPendingTicks() { surface.cancelPendingTicks(); }
    @Override public void attachFrameRateTarget(View view) { if (scheduler != null) scheduler.attachFrameRateTarget(view); }
    @Override public String lastError() { return surface.lastError(); }
    @Override public RuntimeSurface runtimeSurface() { return surface; }
    @Override public int send(EventWriter writer) { return surface.send(writer); }
    @Override public int sendEx(EventWriter writer, int[] outDisposition) { return surface.sendEx(writer, outDisposition); }
    @Override public boolean handlesRawPointer() { return surface.handlesRawPointer(); }
    @Override public int setGestureSettings(float ts, float md, int lp, int dt, float mf) { return surface.setGestureSettings(ts, md, lp, dt, mf); }
    @Override public int setReducedMotion(boolean reduced) { return surface.setReducedMotion(reduced); }
    @Override public boolean dispatchesSynchronously() { return surface.dispatchesSynchronously(); }
    @Override public int scrollBy(int nodeId, float dx, float dy) { return surface.scrollBy(nodeId, dx, dy); }
    @Override public long pressHit(float x, float y) { return surface.pressHit(x, y); }
    @Override public int focusTraverse(int cur, int dir, int flags, int[] outTarget, int[] outFlags) { return surface.focusTraverse(cur, dir, flags, outTarget, outFlags); }
    @Override public ByteBuffer resource(int id) { return surface.resource(id); }
    @Override public Key64 resourceKind() { return surface.resourceKind(); }
    @Override public void close() { surface.close(); }
}
