package io.github.nativeview.modules.widgets;

import java.nio.ByteBuffer;

/**
 * JNI bridge and pluggable {@link Backend} abstraction over the 10 stateless C ABI functions in
 * {@code packages/modules/widgets/include/nv_widgets_scene.h} (implemented in
 * {@code jni/NvWidgetsJni.cpp}).
 *
 * <p>Production Android apps use {@link #nativeBackend()} (backed by {@code NvWidgetsJni.cpp});
 * unit and Robolectric tests can inject an in-process {@link Backend} via {@link #setBackend}.
 */
public final class NvWidgetsNativeBridge {

    /** Native-or-test provider backend implementing the {@code nv_widgets_scene.h} contract. */
    public interface Backend {
        int configureContainer(String containerDir);

        byte[] getTimeline(String kind, int family, byte[] config, int[] outStatus);

        byte[] dispatchAction(byte[] reqBytes, int[] outStatus);

        byte[] completeHttpAction(byte[] respBytes, int[] outStatus);

        byte[] listConfigOptions(String kind, String query, int[] outStatus);

        long batchBegin(String kind, int family, byte[] config, int[] outStatus);

        int batchRender(long batchHandle, long effectiveEpochS, byte[] stateBytes, long[] header, ByteBuffer[] slabs);

        byte[] batchResourcePayload(long batchHandle, int resourceId, long[] outKind, int[] outStatus);

        void batchEnd(long batchHandle);
    }

    private static final Backend NATIVE_BACKEND = new NativeBackend();
    private static volatile Backend activeBackend = NATIVE_BACKEND;

    private NvWidgetsNativeBridge() {}

    /** Returns the built-in JNI-backed {@link Backend}. */
    public static Backend nativeBackend() {
        return NATIVE_BACKEND;
    }

    /** Returns the currently active process-wide {@link Backend} (defaults to {@link #nativeBackend()}). */
    public static Backend backend() {
        return activeBackend;
    }

    /** Overrides the active {@link Backend} (pass {@code null} to restore {@link #nativeBackend()}). */
    public static void setBackend(Backend backend) {
        activeBackend = backend != null ? backend : NATIVE_BACKEND;
    }

    // ---- JNI native entry points (implemented in jni/NvWidgetsJni.cpp) -----------------------

    public static native int nativeConfigureContainer(String containerDir);

    public static native byte[] nativeGetTimeline(String kind, int family, byte[] config, int[] outStatus);

    public static native byte[] nativeDispatchAction(byte[] reqBytes, int[] outStatus);

    public static native byte[] nativeCompleteHttpAction(byte[] respBytes, int[] outStatus);

    public static native byte[] nativeListConfigOptions(String kind, String query, int[] outStatus);

    public static native long nativeBatchBegin(String kind, int family, byte[] config, int[] outStatus);

    public static native int nativeBatchRender(
            long batchHandle, long effectiveEpochS, byte[] stateBytes, long[] header, ByteBuffer[] slabs);

    public static native byte[] nativeBatchResourcePayload(
            long batchHandle, int resourceId, long[] outKind, int[] outStatus);

    public static native void nativeBatchEnd(long batchHandle);

    private static final class NativeBackend implements Backend {
        @Override
        public int configureContainer(String containerDir) {
            return nativeConfigureContainer(containerDir);
        }

        @Override
        public byte[] getTimeline(String kind, int family, byte[] config, int[] outStatus) {
            return nativeGetTimeline(kind, family, config, outStatus);
        }

        @Override
        public byte[] dispatchAction(byte[] reqBytes, int[] outStatus) {
            return nativeDispatchAction(reqBytes, outStatus);
        }

        @Override
        public byte[] completeHttpAction(byte[] respBytes, int[] outStatus) {
            return nativeCompleteHttpAction(respBytes, outStatus);
        }

        @Override
        public byte[] listConfigOptions(String kind, String query, int[] outStatus) {
            return nativeListConfigOptions(kind, query, outStatus);
        }

        @Override
        public long batchBegin(String kind, int family, byte[] config, int[] outStatus) {
            return nativeBatchBegin(kind, family, config, outStatus);
        }

        @Override
        public int batchRender(
                long batchHandle, long effectiveEpochS, byte[] stateBytes, long[] header, ByteBuffer[] slabs) {
            return nativeBatchRender(batchHandle, effectiveEpochS, stateBytes, header, slabs);
        }

        @Override
        public byte[] batchResourcePayload(long batchHandle, int resourceId, long[] outKind, int[] outStatus) {
            return nativeBatchResourcePayload(batchHandle, resourceId, outKind, outStatus);
        }

        @Override
        public void batchEnd(long batchHandle) {
            nativeBatchEnd(batchHandle);
        }
    }
}
