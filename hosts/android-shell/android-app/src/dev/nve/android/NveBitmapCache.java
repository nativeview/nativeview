package dev.nve.android;

import android.content.ComponentCallbacks2;
import android.content.Context;
import android.content.res.AssetManager;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.ImageDecoder;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.util.LruCache;

import dev.nve.host.generated.NveTables;

import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicLong;
import java.util.function.Consumer;

/**
 * Thread-safe byte-bounded quantized-LRU {@link Bitmap} cache with off-UI thumbnail decoding
 * ({@link ImageDecoder} on API 28+ using {@link ByteBuffer#wrap(byte[])} for API 28-30 compat,
 * two-pass {@link BitmapFactory} with reopened {@link AssetManager} streams below API 28 or on
 * JVM/Robolectric), generation-fenced {@link #onTrimMemory(int)} / {@link #onLowMemory()}, and
 * strict {@code applicationContext}-only background references (zero {@code Activity} leaks).
 */
final class NveBitmapCache {
    static final int SMALL_ICON_NATURAL_THRESHOLD_PX = 256;
    static final int SYNC_INLINE_DECODE_MAX_BYTES = 4096;
    private static final int MAX_PENDING_JOBS = 64;
    private static final int[] DECODE_BUCKETS = {
        32, 64, 96, 128, 192, 256, 384, 512, 768, 1024, 1536, 2048, 4096
    };

    private static volatile NveBitmapCache instance;

    static NveBitmapCache shared() {
        NveBitmapCache local = instance;
        if (local == null) {
            synchronized (NveBitmapCache.class) {
                local = instance;
                if (local == null) {
                    final long eighthHeap = Runtime.getRuntime().maxMemory() / 8L;
                    final int budget = (int) Math.max(
                            4L * 1024L * 1024L,
                            Math.min(eighthHeap, 64L * 1024L * 1024L));
                    local = new NveBitmapCache(budget);
                    instance = local;
                }
            }
        }
        return local;
    }

    private final int maxBytes;
    private final LruCache<String, Bitmap> lru;
    private final AtomicLong generation = new AtomicLong(1L);
    private final Object inflightLock = new Object();
    private final Map<String, List<Consumer<Bitmap>>> inFlight = new HashMap<>();
    private final Handler mainHandler = new Handler(Looper.getMainLooper());
    private final ExecutorService executor;
    private int pendingJobs;

    NveBitmapCache(int maxBytes) {
        this.maxBytes = Math.max(64 * 1024, maxBytes);
        this.lru = new LruCache<String, Bitmap>(this.maxBytes) {
            @Override
            protected int sizeOf(String key, Bitmap value) {
                return Math.max(1, value.getAllocationByteCount());
            }
        };
        final int threads = Math.max(1, Math.min(4, Runtime.getRuntime().availableProcessors() / 2));
        final AtomicInteger idx = new AtomicInteger(0);
        this.executor = Executors.newFixedThreadPool(threads, r -> {
            final Thread t = new Thread(r, "nve-img-decode-" + idx.getAndIncrement());
            t.setDaemon(true);
            return t;
        });
    }

    static int quantizeBucket(int px) {
        if (px <= 0) return 0;
        for (int b : DECODE_BUCKETS) {
            if (px <= b) return b;
        }
        return 0;
    }

    static int requestedBucket(int reqW, int reqH, int fit) {
        if (fit == NveTables.Values.ImageFit.NONE || reqW <= 0 || reqH <= 0) return 0;
        return quantizeBucket(Math.max(reqW, reqH));
    }

    static int computeTargetBucket(int rawW, int rawH, int reqW, int reqH, int fit) {
        if (rawW <= 0 || rawH <= 0) return 0;
        final int natMax = Math.max(rawW, rawH);
        if (natMax <= SMALL_ICON_NATURAL_THRESHOLD_PX || fit == NveTables.Values.ImageFit.NONE) {
            return 0;
        }
        if (reqW <= 0 || reqH <= 0) return 0;
        final float sx = (float) reqW / (float) rawW;
        final float sy = (float) reqH / (float) rawH;
        final float scale = (fit == NveTables.Values.ImageFit.COVER || fit == NveTables.Values.ImageFit.FILL)
                ? Math.max(sx, sy)
                : Math.min(sx, sy);
        if (!Float.isFinite(scale) || scale >= 1f) return 0;
        final int needed = (int) Math.ceil(Math.max(1f, natMax * scale));
        if (needed >= natMax) return 0;
        return quantizeBucket(needed);
    }

    /** Power-of-two {@link BitmapFactory.Options#inSampleSize} skipping small icons ({@code <= 256px}). */
    static int calculateInSampleSize(int rawW, int rawH, int reqW, int reqH) {
        if (rawW <= 0 || rawH <= 0 || reqW <= 0 || reqH <= 0) return 1;
        if (Math.max(rawW, rawH) <= SMALL_ICON_NATURAL_THRESHOLD_PX) return 1;
        int sample = 1;
        while ((rawW / (sample * 2)) >= reqW && (rawH / (sample * 2)) >= reqH) {
            sample *= 2;
        }
        return sample;
    }

    static String bucketKey(String srcKey, int bucketPx) {
        return bucketPx <= 0 ? srcKey : (srcKey + "#b" + bucketPx);
    }

    int maxBytes() {
        return maxBytes;
    }

    int sizeBytes() {
        return lru.size();
    }

    int entryCount() {
        return lru.snapshot().size();
    }

    long currentGeneration() {
        return generation.get();
    }

    Bitmap getSync(String srcKey, int reqW, int reqH, int fit) {
        if (srcKey == null || srcKey.isEmpty()) return null;
        final Bitmap nat = lru.get(srcKey);
        if (nat != null) return nat;
        final int bucket = requestedBucket(reqW, reqH, fit);
        if (bucket > 0) {
            final Bitmap exact = lru.get(bucketKey(srcKey, bucket));
            if (exact != null) return exact;
        }
        return null;
    }

    void put(String key, Bitmap bitmap) {
        if (key != null && !key.isEmpty() && bitmap != null && bitmap.getAllocationByteCount() <= maxBytes) {
            lru.put(key, bitmap);
        }
    }

    /**
     * Looks up a cached bitmap or schedules off-UI downscaled decode. Small inline payloads
     * ({@code <= 4 KiB}) and synchronous callers decode inline immediately; larger / {@code file://}
     * / {@code asset://} loads run off-UI with {@code applicationContext} only and deliver on the
     * main thread if {@link #generation} has not advanced.
     */
    Bitmap lookupOrLoad(
            Context context,
            String srcKey,
            byte[] inlineBytes,
            String url,
            int reqW,
            int reqH,
            int fit,
            boolean asyncAllowed,
            Consumer<Bitmap> onReady) {
        if (srcKey == null || srcKey.isEmpty()) return null;
        final Bitmap hit = getSync(srcKey, reqW, reqH, fit);
        if (hit != null) return hit;

        final Context appContext = context != null && context.getApplicationContext() != null
                ? context.getApplicationContext()
                : context;
        final int bucket = requestedBucket(reqW, reqH, fit);
        final String fullKey = bucketKey(srcKey, bucket);
        final boolean isTinyInline = inlineBytes != null && inlineBytes.length <= SYNC_INLINE_DECODE_MAX_BYTES;

        if (!asyncAllowed || isTinyInline || onReady == null) {
            final Bitmap decoded = decodeScaledSync(appContext, inlineBytes, url, reqW, reqH, fit);
            if (decoded != null) {
                final int natMax = Math.max(decoded.getWidth(), decoded.getHeight());
                final String storeKey = (bucket == 0 || natMax <= SMALL_ICON_NATURAL_THRESHOLD_PX) ? srcKey : fullKey;
                put(storeKey, decoded);
            }
            return decoded;
        }

        final long expectedGen = generation.get();
        final byte[] bytesCopy = inlineBytes != null ? inlineBytes.clone() : null;
        final boolean shouldSubmit;
        synchronized (inflightLock) {
            List<Consumer<Bitmap>> waiters = inFlight.get(fullKey);
            if (waiters != null) {
                waiters.add(onReady);
                return null;
            }
            if (pendingJobs >= MAX_PENDING_JOBS) {
                return null;
            }
            waiters = new ArrayList<>(1);
            waiters.add(onReady);
            inFlight.put(fullKey, waiters);
            pendingJobs++;
            shouldSubmit = true;
        }

        if (shouldSubmit) {
            executor.execute(() -> {
                Bitmap decoded = null;
                if (generation.get() == expectedGen) {
                    decoded = decodeScaledSync(appContext, bytesCopy, url, reqW, reqH, fit);
                }
                final List<Consumer<Bitmap>> callbacks;
                final boolean committed;
                synchronized (inflightLock) {
                    callbacks = inFlight.remove(fullKey);
                    if (pendingJobs > 0) pendingJobs--;
                    if (decoded != null && generation.get() == expectedGen) {
                        final int natMax = Math.max(decoded.getWidth(), decoded.getHeight());
                        final String storeKey = (bucket == 0 || natMax <= SMALL_ICON_NATURAL_THRESHOLD_PX)
                                ? srcKey : fullKey;
                        put(storeKey, decoded);
                        committed = true;
                    } else {
                        committed = false;
                    }
                }
                if (committed && callbacks != null && !callbacks.isEmpty()) {
                    final Bitmap ready = decoded;
                    mainHandler.post(() -> {
                        for (int i = 0; i < callbacks.size(); i++) {
                            callbacks.get(i).accept(ready);
                        }
                    });
                }
            });
        }
        return null;
    }

    @SuppressWarnings("deprecation")
    void onTrimMemory(int level) {
        if (level >= ComponentCallbacks2.TRIM_MEMORY_COMPLETE
                || level == ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL) {
            clear();
        } else if (level >= ComponentCallbacks2.TRIM_MEMORY_BACKGROUND) {
            lru.trimToSize(maxBytes / 4);
        } else if (level >= ComponentCallbacks2.TRIM_MEMORY_RUNNING_MODERATE
                || level == ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN) {
            lru.trimToSize(maxBytes / 2);
        }
    }

    void onLowMemory() {
        clear();
    }

    void clear() {
        generation.incrementAndGet();
        lru.evictAll();
        synchronized (inflightLock) {
            inFlight.clear();
        }
    }

    static Bitmap decodeScaledSync(Context appContext, byte[] inlineBytes, String url, int reqW, int reqH, int fit) {
        try {
            if (inlineBytes != null) {
                return decodeByteArrayScaled(inlineBytes, reqW, reqH, fit);
            }
            if (url == null || url.isEmpty()) return null;
            if (url.startsWith("asset://") && appContext != null) {
                return decodeAssetScaled(appContext.getAssets(), url.substring("asset://".length()), reqW, reqH, fit);
            }
            if (url.startsWith("file://")) {
                return decodeFileScaled(url.substring("file://".length()), reqW, reqH, fit);
            }
        } catch (Exception ignored) {
            return null;
        }
        return null;
    }

    private static Bitmap decodeByteArrayScaled(byte[] bytes, int reqW, int reqH, int fit) {
        if (bytes.length == 0) return null;
        if (Build.VERSION.SDK_INT >= 28) {
            try {
                // `ImageDecoder.createSource(ByteBuffer)` is API 28+ (`byte[]` overload is API 31+).
                final ImageDecoder.Source source = ImageDecoder.createSource(ByteBuffer.wrap(bytes));
                return decodeWithImageDecoder(source, reqW, reqH, fit);
            } catch (Throwable ignored) {
                // Fall back to two-pass BitmapFactory (e.g. under Robolectric / unsupported format).
            }
        }
        final BitmapFactory.Options bounds = new BitmapFactory.Options();
        bounds.inJustDecodeBounds = true;
        BitmapFactory.decodeByteArray(bytes, 0, bytes.length, bounds);
        final BitmapFactory.Options opts = buildSampleOptions(bounds.outWidth, bounds.outHeight, reqW, reqH, fit);
        return BitmapFactory.decodeByteArray(bytes, 0, bytes.length, opts);
    }

    private static Bitmap decodeAssetScaled(AssetManager assets, String assetPath, int reqW, int reqH, int fit)
            throws IOException {
        if (Build.VERSION.SDK_INT >= 28) {
            try {
                final ImageDecoder.Source source = ImageDecoder.createSource(assets, assetPath);
                return decodeWithImageDecoder(source, reqW, reqH, fit);
            } catch (Throwable ignored) {
                // Fall back to two-pass BitmapFactory reopening AssetInputStream cleanly.
            }
        }
        final BitmapFactory.Options bounds = new BitmapFactory.Options();
        bounds.inJustDecodeBounds = true;
        try (InputStream in1 = assets.open(assetPath)) {
            BitmapFactory.decodeStream(in1, null, bounds);
        }
        final BitmapFactory.Options opts = buildSampleOptions(bounds.outWidth, bounds.outHeight, reqW, reqH, fit);
        // Always reopen AssetInputStream between passes (`reset()` is unsupported on compressed assets).
        try (InputStream in2 = assets.open(assetPath)) {
            return BitmapFactory.decodeStream(in2, null, opts);
        }
    }

    private static Bitmap decodeFileScaled(String path, int reqW, int reqH, int fit) {
        if (Build.VERSION.SDK_INT >= 28) {
            try {
                final ImageDecoder.Source source = ImageDecoder.createSource(new File(path));
                return decodeWithImageDecoder(source, reqW, reqH, fit);
            } catch (Throwable ignored) {
                // Fall back to two-pass BitmapFactory.
            }
        }
        final BitmapFactory.Options bounds = new BitmapFactory.Options();
        bounds.inJustDecodeBounds = true;
        BitmapFactory.decodeFile(path, bounds);
        final BitmapFactory.Options opts = buildSampleOptions(bounds.outWidth, bounds.outHeight, reqW, reqH, fit);
        return BitmapFactory.decodeFile(path, opts);
    }

    private static BitmapFactory.Options buildSampleOptions(int rawW, int rawH, int reqW, int reqH, int fit) {
        final BitmapFactory.Options opts = new BitmapFactory.Options();
        final int bucket = computeTargetBucket(rawW, rawH, reqW, reqH, fit);
        if (bucket > 0 && rawW > 0 && rawH > 0) {
            final int maxDim = Math.max(rawW, rawH);
            final int scaledW = Math.max(1, (int) Math.round((double) rawW * bucket / maxDim));
            final int scaledH = Math.max(1, (int) Math.round((double) rawH * bucket / maxDim));
            opts.inSampleSize = calculateInSampleSize(rawW, rawH, scaledW, scaledH);
        }
        return opts;
    }

    private static Bitmap decodeWithImageDecoder(ImageDecoder.Source source, int reqW, int reqH, int fit)
            throws IOException {
        if (Build.VERSION.SDK_INT < 28) return null;
        return ImageDecoder.decodeBitmap(source, (decoder, info, src) -> {
            decoder.setAllocator(ImageDecoder.ALLOCATOR_SOFTWARE);
            final int rawW = info.getSize().getWidth();
            final int rawH = info.getSize().getHeight();
            final int bucket = computeTargetBucket(rawW, rawH, reqW, reqH, fit);
            if (bucket > 0 && rawW > 0 && rawH > 0) {
                final int maxDim = Math.max(rawW, rawH);
                if (bucket < maxDim) {
                    final int dstW = Math.max(1, (int) Math.round((double) rawW * bucket / maxDim));
                    final int dstH = Math.max(1, (int) Math.round((double) rawH * bucket / maxDim));
                    decoder.setTargetSize(dstW, dstH);
                }
            }
        });
    }
}
