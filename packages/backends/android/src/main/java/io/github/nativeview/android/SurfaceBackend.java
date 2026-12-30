package io.github.nativeview.android;

import android.view.View;

import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.RuntimeSurface;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SurfaceMeasure;
import io.github.nativeview.host.generated.NvRuntimeAbi;

/** Internal runtime abstraction: {@link RuntimeSurfaceBackend} in production, fakes in Robolectric tests. */
interface SurfaceBackend extends FrameHost, AutoCloseable {
    @FunctionalInterface
    interface FrameListener extends RuntimeSurface.FrameConsumer {
        @Override default void onFrame(SceneReader scene, RuntimeSurface host) { onFrame(scene, (FrameHost) host); }
        @Override default void afterFrame(RuntimeSurface host) { afterFrame((FrameHost) host); }
        void onFrame(SceneReader scene, FrameHost host);
        default void afterFrame(FrameHost host) {}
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
    default int setLeafMeasurer(Key64 tableKey, NativeRuntime.LeafMeasurer measurer) { return NvRuntimeAbi.STATUS_OK; }
    int setProps(byte[] binMap, boolean[] outChanged);
    byte[] drainEmittedEvents();
    int measureSurface(float minWidthDp, float minHeightDp, float maxWidthDp, float maxHeightDp, int flags, float[] outMeasure);
    SurfaceMeasure measureSurface(float minWidthDp, float minHeightDp, float maxWidthDp, float maxHeightDp, int flags);
    int setIntrinsicSizeInvalidatedListener(Runnable listener);
    int pushHostEvent(int serviceId, int eventId, byte[] payload);
    default int notifyMemoryPressure(int level) { return NvRuntimeAbi.STATUS_OK; }
    boolean render();
    default void pauseRendering() {}
    default void resumeRendering() {}
    default void attachFrameRateTarget(View view) {}
    String lastError();
    RuntimeSurface runtimeSurface();

    @Override
    void close();
}
