package io.github.nativeview.modules.gpu_canvas;

import android.graphics.Bitmap;
import android.graphics.ColorSpace;
import android.hardware.HardwareBuffer;
import android.os.Build;

import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.function.IntConsumer;

/**
 * Thread-safe latest-frame store for {@code nv.gpu_surface} on Android.
 *
 * <p>Retains owned {@link Bitmap}s (copied from validated CPU RGBA8/BGRA8 frames or wrapped from
 * retained {@code AHardwareBuffer} handles on Android API 29+) so zero producer pointers ever
 * outlive a publish call across hot reloads.
 */
public final class GpuSurfaceFrameStore {
    public static final int MAX_SURFACE_DIMENSION = 16384;
    public static final int PIXEL_FORMAT_BGRA8 = 0;
    public static final int PIXEL_FORMAT_RGBA8 = 1;
    private static final long MAX_CPU_FRAME_BYTES = 256L * 1024L * 1024L;

    private static final GpuSurfaceFrameStore SHARED = new GpuSurfaceFrameStore();

    public static final class Frame {
        public final int surfaceId;
        public final int width;
        public final int height;
        public final long frameSeq;
        public final long ownerSurfaceToken;
        public final Bitmap bitmap;
        private final HardwareBuffer hardwareBuffer;
        private final long nativeAhbHandle;

        Frame(
                int surfaceId,
                int width,
                int height,
                long frameSeq,
                long ownerSurfaceToken,
                Bitmap bitmap,
                HardwareBuffer hardwareBuffer,
                long nativeAhbHandle) {
            this.surfaceId = surfaceId;
            this.width = width;
            this.height = height;
            this.frameSeq = frameSeq;
            this.ownerSurfaceToken = ownerSurfaceToken;
            this.bitmap = bitmap;
            this.hardwareBuffer = hardwareBuffer;
            this.nativeAhbHandle = nativeAhbHandle;
        }

        void releaseNative() {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && hardwareBuffer != null) {
                hardwareBuffer.close();
            }
            if (nativeAhbHandle != 0L) {
                GpuSurfaceNative.releaseHardwareBuffer(nativeAhbHandle);
            }
        }
    }

    private final Object lock = new Object();
    private final Map<Integer, Frame> frames = new HashMap<>();
    private final CopyOnWriteArrayList<IntConsumer> observers = new CopyOnWriteArrayList<>();

    public static GpuSurfaceFrameStore shared() {
        return SHARED;
    }

    public boolean publishCpuFrame(
            long ownerSurfaceToken,
            int surfaceId,
            int width,
            int height,
            int strideBytes,
            int pixelFormat,
            long frameSeq,
            byte[] pixels) {
        if (surfaceId == 0
                || width <= 0
                || height <= 0
                || width > MAX_SURFACE_DIMENSION
                || height > MAX_SURFACE_DIMENSION
                || pixels == null) {
            return false;
        }
        if (pixelFormat != PIXEL_FORMAT_RGBA8 && pixelFormat != PIXEL_FORMAT_BGRA8) {
            return false;
        }
        final long minRow = (long) width * 4L;
        if (strideBytes < minRow) {
            return false;
        }
        final long required = (long) strideBytes * (long) (height - 1) + minRow;
        if (required > MAX_CPU_FRAME_BYTES || pixels.length < required) {
            return false;
        }

        final byte[] rgbaTight = new byte[(int) (minRow * (long) height)];
        final boolean isBgra = (pixelFormat == PIXEL_FORMAT_BGRA8);
        for (int y = 0; y < height; y++) {
            final int srcRow = y * strideBytes;
            final int dstRow = y * (int) minRow;
            if (!isBgra) {
                System.arraycopy(pixels, srcRow, rgbaTight, dstRow, (int) minRow);
            } else {
                for (int x = 0; x < width; x++) {
                    final int s = srcRow + x * 4;
                    final int d = dstRow + x * 4;
                    rgbaTight[d] = pixels[s + 2];
                    rgbaTight[d + 1] = pixels[s + 1];
                    rgbaTight[d + 2] = pixels[s];
                    rgbaTight[d + 3] = pixels[s + 3];
                }
            }
        }

        final Bitmap bmp = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
        if (bmp == null) {
            return false;
        }
        bmp.copyPixelsFromBuffer(ByteBuffer.wrap(rgbaTight));
        putFrame(new Frame(surfaceId, width, height, frameSeq, ownerSurfaceToken, bmp, null, 0L));
        return true;
    }

    public boolean publishHardwareBuffer(
            long ownerSurfaceToken,
            int surfaceId,
            int width,
            int height,
            long frameSeq,
            long rawHandle) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
            return false;
        }
        if (surfaceId == 0
                || width <= 0
                || height <= 0
                || width > MAX_SURFACE_DIMENSION
                || height > MAX_SURFACE_DIMENSION
                || rawHandle == 0L) {
            return false;
        }
        if (!GpuSurfaceNative.retainHardwareBuffer(rawHandle)) {
            return false;
        }
        HardwareBuffer hb = null;
        try {
            final Object wrapped = GpuSurfaceNative.wrapHardwareBuffer(rawHandle);
            if (!(wrapped instanceof HardwareBuffer)) {
                GpuSurfaceNative.releaseHardwareBuffer(rawHandle);
                return false;
            }
            hb = (HardwareBuffer) wrapped;
            final Bitmap bmp =
                    Bitmap.wrapHardwareBuffer(hb, ColorSpace.get(ColorSpace.Named.SRGB));
            if (bmp == null) {
                hb.close();
                GpuSurfaceNative.releaseHardwareBuffer(rawHandle);
                return false;
            }
            putFrame(new Frame(surfaceId, width, height, frameSeq, ownerSurfaceToken, bmp, hb, rawHandle));
            return true;
        } catch (Throwable t) {
            if (hb != null) {
                hb.close();
            }
            GpuSurfaceNative.releaseHardwareBuffer(rawHandle);
            return false;
        }
    }

    private void putFrame(Frame frame) {
        final Frame prev;
        synchronized (lock) {
            prev = frames.put(frame.surfaceId, frame);
        }
        if (prev != null) {
            prev.releaseNative();
        }
        notifyObservers(frame.surfaceId);
    }

    public Frame latest(int surfaceId) {
        if (surfaceId == 0) return null;
        synchronized (lock) {
            return frames.get(surfaceId);
        }
    }

    public void removeSurface(int surfaceId) {
        if (surfaceId == 0) return;
        final Frame prev;
        synchronized (lock) {
            prev = frames.remove(surfaceId);
        }
        if (prev != null) {
            prev.releaseNative();
            notifyObservers(surfaceId);
        }
    }

    public void onSurfaceTeardown(long surfaceToken) {
        final int targetSurface = (int) (surfaceToken & 0xFFFFFFFFL);
        final int targetGen = (int) (surfaceToken >>> 32);
        final List<Frame> dropped = new ArrayList<>();
        synchronized (lock) {
            final Iterator<Map.Entry<Integer, Frame>> it = frames.entrySet().iterator();
            while (it.hasNext()) {
                final Frame f = it.next().getValue();
                final int ownerSurface = (int) (f.ownerSurfaceToken & 0xFFFFFFFFL);
                final int ownerGen = (int) (f.ownerSurfaceToken >>> 32);
                if (ownerSurface == targetSurface && (targetGen == 0 || ownerGen == targetGen)) {
                    dropped.add(f);
                    it.remove();
                }
            }
        }
        for (Frame f : dropped) {
            f.releaseNative();
            notifyObservers(f.surfaceId);
        }
    }

    public void clear() {
        final List<Frame> dropped;
        synchronized (lock) {
            dropped = new ArrayList<>(frames.values());
            frames.clear();
        }
        for (Frame f : dropped) {
            f.releaseNative();
            notifyObservers(f.surfaceId);
        }
    }

    public void addObserver(IntConsumer observer) {
        if (observer != null) {
            observers.add(observer);
        }
    }

    public void removeObserver(IntConsumer observer) {
        if (observer != null) {
            observers.remove(observer);
        }
    }

    private void notifyObservers(int surfaceId) {
        for (IntConsumer obs : observers) {
            obs.accept(surfaceId);
        }
    }
}
