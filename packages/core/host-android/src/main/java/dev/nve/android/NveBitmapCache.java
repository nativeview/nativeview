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

import dev.nve.host.generated.NveImageCachePolicy;
import dev.nve.host.generated.NveTables;

import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.Executor;
import java.util.concurrent.Executors;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicLong;
import java.util.function.Consumer;

/**
 * Thread-safe byte-bounded quantized-LRU {@link Bitmap} cache with off-UI thumbnail decoding
 * ({@link ImageDecoder} on API 28+ using {@link ByteBuffer#wrap(byte[])} for API 28-30 compat,
 * two-pass {@link BitmapFactory} with reopened {@link AssetManager} streams below API 28 or on
 * JVM/Robolectric), generation-fenced {@link #onTrimMemory(int)} / {@link #onLowMemory()}, and
 * strict {@code applicationContext}-only background references (zero {@code Activity} leaks).
 *
 * <p>Shared by both retained-mode Android hosts (the View-based {@code android-shell} and the
 * Compose {@code compose-kit}), which only re-request an image when its node changes. Delivery is
 * therefore decoupled from residency: {@link #lookupOrLoad} hands every current-generation decode
 * to its callbacks even when the bitmap is too large to cache, and calls them with {@code null}
 * ("request again") whenever the request was fenced by a {@link #clear() purge} or deferred by a
 * full queue. A decode that fails delivers nothing (a broken image stays empty).
 */
public final class NveBitmapCache implements AutoCloseable {
    static final int SMALL_ICON_NATURAL_THRESHOLD_PX = NveImageCachePolicy.SMALL_ICON_NATURAL_THRESHOLD_PX;
    static final int SYNC_INLINE_DECODE_MAX_BYTES = NveImageCachePolicy.SYNC_INLINE_DECODE_MAX_BYTES;
    private static final int MAX_PENDING_JOBS = NveImageCachePolicy.MAX_PENDING_DECODE_JOBS;
    /** Bound on callbacks waiting for queue space (stale ones belong to long-unbound views). */
    private static final int MAX_DEFERRED = 1024;
    private static final long START_NANOS = System.nanoTime();

    private static volatile NveBitmapCache instance;

    public static NveBitmapCache shared() {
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
    private final Object nativeLock = new Object();
    private long nativeHandle;
    private final LruCache<String, Bitmap> lru;
    /**
     * Natural (raw) dimensions per source, from a decode or a header peek: lookups then use the
     * aspect-aware bucket the decoder targets. {@link #UNREADABLE_HEADER} marks inline bytes whose
     * header could not be read, so it is not re-read on every request.
     */
    private final LruCache<String, int[]> dimensions = new LruCache<>(1024);
    private final AtomicLong generation = new AtomicLong(1L);
    private final Object inflightLock = new Object();
    /**
     * Newest generation queued or decoding per request key plus its waiters: requests dedup only
     * against same-or-newer generations, and a finishing job takes only its own waiters, so a
     * stale pre-trim worker never swallows a post-trim request.
     */
    private final Map<String, InFlight> inFlight = new HashMap<>();
    /** Requests that found the queue full; woken ("request again") as capacity frees up. */
    private final ArrayDeque<Consumer<Bitmap>> deferred = new ArrayDeque<>();
    private final Handler mainHandler = new Handler(Looper.getMainLooper());
    private final Executor executor;
    private int pendingJobs;
    /** Process-wide {@code ComponentCallbacks2} registration shared by every embedding surface. */
    private ComponentCallbacks2 componentCallbacks;
    private Context componentCallbacksContext;
    private int componentCallbackRefs;

    private static final int[] UNREADABLE_HEADER = new int[0];

    public NveBitmapCache(int maxBytes) {
        this(maxBytes, defaultExecutor());
    }

    /** A cache decoding on {@code executor} (tests inject a gated one to land purges mid-decode). */
    public NveBitmapCache(int maxBytes, Executor executor) {
        this.maxBytes = Math.max(64 * 1024, maxBytes);
        this.nativeHandle = NveNativeImageCache.tryCreate(128, this.maxBytes);
        this.lru = new LruCache<String, Bitmap>(this.maxBytes) {
            @Override
            protected int sizeOf(String key, Bitmap value) {
                return Math.max(1, value.getAllocationByteCount());
            }
        };
        this.executor = executor;
    }

    private static Executor defaultExecutor() {
        final int threads = Math.max(1, Math.min(4, Runtime.getRuntime().availableProcessors() / 2));
        final AtomicInteger idx = new AtomicInteger(0);
        return Executors.newFixedThreadPool(threads, r -> {
            final Thread t = new Thread(r, "nve-img-decode-" + idx.getAndIncrement());
            t.setDaemon(true);
            return t;
        });
    }

    static int quantizeBucket(int px) {
        if (px <= 0) return 0;
        for (int i = 0; i < NveImageCachePolicy.IMAGE_DECODE_BUCKETS_COUNT; i++) {
            final int b = NveImageCachePolicy.imageDecodeBuckets(i);
            if (px <= b) return b;
        }
        return 0;
    }

    /** Cache key of an inline {@code ImageSrc::EncodedBytes} resource. */
    public static String encodedKey(int resource, byte[] bytes) {
        return "nve-res://enc/" + resource + "/" + bytes.length + "/" + Arrays.hashCode(bytes);
    }

    public static int requestedBucket(int reqW, int reqH, int fit) {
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

    private static final class InFlight {
        final long gen;
        final List<Consumer<Bitmap>> waiters = new ArrayList<>(1);

        InFlight(long gen) {
            this.gen = gen;
        }
    }

    /** A decoded bitmap, its raw (natural) size, and whether it is full resolution (orientation-agnostic). */
    static final class Decoded {
        final Bitmap bitmap;
        final int rawW;
        final int rawH;
        final boolean natural;

        Decoded(Bitmap bitmap, int rawW, int rawH) {
            this.bitmap = bitmap;
            this.rawW = rawW;
            this.rawH = rawH;
            this.natural = rawW > 0 && rawH > 0
                    && Math.max(bitmap.getWidth(), bitmap.getHeight()) >= Math.max(rawW, rawH)
                    && Math.min(bitmap.getWidth(), bitmap.getHeight()) >= Math.min(rawW, rawH);
        }
    }

    /**
     * Full-resolution bitmaps live under the natural {@code srcKey} (they satisfy every size);
     * downscaled ones under the aspect-aware bucket the decoder targeted for {@code reqW x reqH}.
     */
    static String storeKey(String srcKey, Decoded decoded, int reqW, int reqH, int fit) {
        return decoded.natural
                ? srcKey
                : bucketKey(srcKey, computeTargetBucket(decoded.rawW, decoded.rawH, reqW, reqH, fit));
    }

    /** {@code <= 4 KiB} AND header max edge {@code <= 256 px}: safe to decode synchronously. */
    static boolean isTinyEncoded(byte[] bytes) {
        if (bytes == null || bytes.length > SYNC_INLINE_DECODE_MAX_BYTES) return false;
        final BitmapFactory.Options bounds = new BitmapFactory.Options();
        bounds.inJustDecodeBounds = true;
        BitmapFactory.decodeByteArray(bytes, 0, bytes.length, bounds);
        return Math.max(bounds.outWidth, bounds.outHeight) <= SMALL_ICON_NATURAL_THRESHOLD_PX;
    }

    int maxBytes() {
        return maxBytes;
    }

    private static long nowMs() {
        return Math.max(0L, (System.nanoTime() - START_NANOS) / 1_000_000L);
    }

    int sizeBytes() {
        synchronized (nativeLock) {
            if (nativeHandle != 0L) {
                final long[] st = NveNativeImageCache.nativeStats(nativeHandle);
                if (st != null && st.length >= 2) return (int) Math.min(Integer.MAX_VALUE, st[1]);
            }
        }
        return lru.size();
    }

    int entryCount() {
        synchronized (nativeLock) {
            if (nativeHandle != 0L) {
                final long[] st = NveNativeImageCache.nativeStats(nativeHandle);
                if (st != null && st.length >= 1) return (int) Math.min(Integer.MAX_VALUE, st[0]);
            }
        }
        return lru.snapshot().size();
    }

    long currentGeneration() {
        return generation.get();
    }

    /** Natural dimensions if known (a decode or a readable header), else {@code null}. */
    private int[] knownDimensions(String srcKey) {
        final int[] dims = dimensions.get(srcKey);
        return dims != null && dims.length == 2 ? dims : null;
    }

    /** The bucket a request needs: aspect-aware once natural dimensions are known. */
    private int neededBucket(String srcKey, int reqW, int reqH, int fit) {
        final int[] dims = knownDimensions(srcKey);
        return dims != null ? computeTargetBucket(dims[0], dims[1], reqW, reqH, fit) : requestedBucket(reqW, reqH, fit);
    }

    private Bitmap nativeGet(String key) {
        synchronized (nativeLock) {
            if (nativeHandle == 0L) return null;
            final int[] meta = new int[3];
            final Object hit = NveNativeImageCache.nativeLookup(
                    nativeHandle, key, 0f, 0f, nowMs(), meta);
            if (meta[0] == NveNativeImageCache.STATUS_HIT && hit instanceof Bitmap) {
                return (Bitmap) hit;
            }
            if (meta[0] == NveNativeImageCache.STATUS_MISS) {
                NveNativeImageCache.nativeCancel(nativeHandle, key, meta[1], meta[2]);
            }
            return null;
        }
    }

    private void recordFailure(String key) {
        if (key == null || key.isEmpty()) return;
        synchronized (nativeLock) {
            if (nativeHandle == 0L) return;
            final long now = nowMs();
            final int[] meta = new int[3];
            NveNativeImageCache.nativeLookup(nativeHandle, key, 0f, 0f, now, meta);
            if (meta[0] == NveNativeImageCache.STATUS_MISS || meta[0] == NveNativeImageCache.STATUS_IN_FLIGHT) {
                NveNativeImageCache.nativeFail(nativeHandle, key, meta[1], meta[2], now);
            }
        }
    }

    public Bitmap getSync(String srcKey, int reqW, int reqH, int fit) {
        if (srcKey == null || srcKey.isEmpty()) return null;
        final int bucket = neededBucket(srcKey, reqW, reqH, fit);
        final Bitmap nativeNat = nativeGet(srcKey);
        if (nativeNat != null) return nativeNat;
        if (bucket > 0) {
            final Bitmap nativeBucket = nativeGet(bucketKey(srcKey, bucket));
            if (nativeBucket != null) return nativeBucket;
        }
        final Bitmap nat = lru.get(srcKey);
        if (nat != null) return nat;
        return bucket > 0 ? lru.get(bucketKey(srcKey, bucket)) : null;
    }

    /** Returns {@code true} when {@code bitmap} became resident (never for over-budget bitmaps). */
    boolean put(String key, Bitmap bitmap) {
        if (key == null || key.isEmpty() || bitmap == null || bitmap.getAllocationByteCount() > maxBytes) {
            return false;
        }
        synchronized (nativeLock) {
            if (nativeHandle != 0L) {
                final long now = nowMs();
                final int[] meta = new int[3];
                NveNativeImageCache.nativeLookup(nativeHandle, key, 0f, 0f, now, meta);
                return NveNativeImageCache.nativeDeliver(
                        nativeHandle,
                        key,
                        meta[1],
                        meta[2],
                        bitmap.getWidth(),
                        bitmap.getHeight(),
                        Math.max(1, bitmap.getAllocationByteCount()),
                        bitmap,
                        now);
            }
        }
        lru.put(key, bitmap);
        return true;
    }

    /**
     * The first-frame bitmap without blocking on I/O: a cache hit, or a synchronous decode of a
     * tiny inline payload ({@link #isTinyEncoded}); otherwise {@code null}.
     */
    public Bitmap peekOrDecodeTiny(
            Context context, String srcKey, byte[] inlineBytes, String url, int reqW, int reqH, int fit) {
        final Bitmap hit = getSync(srcKey, reqW, reqH, fit);
        if (hit != null || !isTinyEncoded(inlineBytes)) return hit;
        return lookupOrLoad(context, srcKey, inlineBytes, url, reqW, reqH, fit, false, null);
    }

    /**
     * Looks up a cached bitmap or schedules an off-UI downscaled decode. Tiny inline payloads and
     * synchronous callers decode immediately; larger / {@code file://} / {@code asset://} loads run
     * off-UI with {@code applicationContext} only and call {@code onReady} on the main thread with
     * the bitmap, or with {@code null} meaning "request again" (see the class protocol).
     */
    public Bitmap lookupOrLoad(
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
        // In-memory bytes reveal their natural size from the header for free.
        if (inlineBytes != null && dimensions.get(srcKey) == null) {
            final BitmapFactory.Options bounds = new BitmapFactory.Options();
            bounds.inJustDecodeBounds = true;
            BitmapFactory.decodeByteArray(inlineBytes, 0, inlineBytes.length, bounds);
            dimensions.put(srcKey, bounds.outWidth > 0 && bounds.outHeight > 0
                    ? new int[] {bounds.outWidth, bounds.outHeight} : UNREADABLE_HEADER);
        }

        if (!asyncAllowed || onReady == null || isTinyEncoded(inlineBytes)) {
            final Decoded decoded = decodeScaledSync(appContext, inlineBytes, url, reqW, reqH, fit);
            if (decoded == null) {
                recordFailure(bucketKey(srcKey, neededBucket(srcKey, reqW, reqH, fit)));
                return null;
            }
            commit(srcKey, decoded, reqW, reqH, fit);
            return decoded.bitmap;
        }

        // Until natural dimensions are known every request shares one decode (which reveals them).
        final String requestKey = knownDimensions(srcKey) != null
                ? bucketKey(srcKey, neededBucket(srcKey, reqW, reqH, fit))
                : srcKey + "#b?";
        final long expectedGen = generation.get();
        final byte[] bytesCopy = inlineBytes != null ? inlineBytes.clone() : null;
        final InFlight owner;
        synchronized (inflightLock) {
            final InFlight existing = inFlight.get(requestKey);
            if (existing != null && existing.gen >= expectedGen) {
                existing.waiters.add(onReady);
                return null;
            }
            if (pendingJobs >= MAX_PENDING_JOBS) {
                if (deferred.size() >= MAX_DEFERRED) deferred.pollFirst();
                deferred.addLast(onReady);
                return null;
            }
            owner = new InFlight(expectedGen);
            owner.waiters.add(onReady);
            inFlight.put(requestKey, owner);
            pendingJobs++;
        }

        executor.execute(() -> {
            final Decoded decoded = generation.get() == expectedGen
                    ? decodeScaledSync(appContext, bytesCopy, url, reqW, reqH, fit)
                    : null;
            final List<Consumer<Bitmap>> callbacks;
            final List<Consumer<Bitmap>> woken = new ArrayList<>();
            final boolean current;
            synchronized (inflightLock) {
                if (inFlight.get(requestKey) == owner) inFlight.remove(requestKey);
                callbacks = new ArrayList<>(owner.waiters);
                owner.waiters.clear();
                if (pendingJobs > 0) pendingJobs--;
                // Drain parked requests against free capacity (all of them once the queue is
                // empty): a woken request that does not re-queue (rebound view, cache hit, joined
                // decode) never strands the ones parked behind it.
                final int wake = pendingJobs == 0
                        ? deferred.size()
                        : Math.min(deferred.size(), MAX_PENDING_JOBS - pendingJobs);
                for (int i = 0; i < wake; i++) woken.add(deferred.pollLast());
                current = generation.get() == expectedGen;
                if (current && decoded != null) {
                    commit(srcKey, decoded, reqW, reqH, fit);
                } else if (current) {
                    recordFailure(bucketKey(srcKey, neededBucket(srcKey, reqW, reqH, fit)));
                }
            }
            // Current generation: deliver the bitmap even when it was too large to cache. Fenced:
            // "request again". Failed decode: nothing (stays empty, never loops).
            final Bitmap result = current ? (decoded != null ? decoded.bitmap : null) : null;
            final boolean deliver = !current || decoded != null;
            mainHandler.post(() -> {
                if (deliver) {
                    for (int i = 0; i < callbacks.size(); i++) callbacks.get(i).accept(result);
                }
                for (int i = 0; i < woken.size(); i++) woken.get(i).accept(null);
            });
        });
        return null;
    }

    /** Records natural dimensions and caches {@code decoded} when it fits (residency is optional). */
    private void commit(String srcKey, Decoded decoded, int reqW, int reqH, int fit) {
        if (decoded.rawW > 0 && decoded.rawH > 0) dimensions.put(srcKey, new int[] {decoded.rawW, decoded.rawH});
        put(storeKey(srcKey, decoded, reqW, reqH, fit), decoded.bitmap);
    }

    /**
     * Registers {@code ComponentCallbacks2} on {@code context.getApplicationContext()} (never an
     * {@code Activity}) once per cache, however many surfaces embed it: each OS trim reaches the
     * cache exactly once. Returns an idempotent release action; the last release unregisters.
     */
    public synchronized Runnable registerComponentCallbacks(Context context) {
        if (componentCallbackRefs++ == 0) {
            componentCallbacksContext = context.getApplicationContext() != null ? context.getApplicationContext() : context;
            componentCallbacks = new ComponentCallbacks2() {
                @Override
                public void onTrimMemory(int level) {
                    NveBitmapCache.this.onTrimMemory(level);
                }

                @Override
                public void onConfigurationChanged(android.content.res.Configuration newConfig) {}

                @Override
                @SuppressWarnings("deprecation")
                public void onLowMemory() {
                    NveBitmapCache.this.onLowMemory();
                }
            };
            componentCallbacksContext.registerComponentCallbacks(componentCallbacks);
        }
        final AtomicBoolean released = new AtomicBoolean(false);
        return () -> {
            if (released.compareAndSet(false, true)) releaseComponentCallbacks();
        };
    }

    private synchronized void releaseComponentCallbacks() {
        if (--componentCallbackRefs == 0) {
            componentCallbacksContext.unregisterComponentCallbacks(componentCallbacks);
            componentCallbacks = null;
            componentCallbacksContext = null;
        }
    }

    @SuppressWarnings("deprecation")
    public void onTrimMemory(int level) {
        if (level >= ComponentCallbacks2.TRIM_MEMORY_COMPLETE
                || level == ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL) {
            clear();
        } else if (level >= ComponentCallbacks2.TRIM_MEMORY_BACKGROUND) {
            synchronized (nativeLock) {
                if (nativeHandle != 0L) {
                    NveNativeImageCache.nativeTrim(nativeHandle, NveNativeImageCache.PRESSURE_BACKGROUND);
                }
            }
            lru.trimToSize(maxBytes / 4);
        } else if (level >= ComponentCallbacks2.TRIM_MEMORY_RUNNING_MODERATE
                || level == ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN) {
            synchronized (nativeLock) {
                if (nativeHandle != 0L) {
                    NveNativeImageCache.nativeTrim(nativeHandle, NveNativeImageCache.PRESSURE_MODERATE);
                }
            }
            lru.trimToSize(maxBytes / 2);
        }
    }

    public void onLowMemory() {
        clear();
    }

    /**
     * Purges every bitmap and bumps the generation; in-flight decodes of older generations then
     * call their waiters with {@code null} ("request again") instead of a stale bitmap.
     */
    public void clear() {
        generation.incrementAndGet();
        synchronized (nativeLock) {
            if (nativeHandle != 0L) {
                NveNativeImageCache.nativeTrim(nativeHandle, NveNativeImageCache.PRESSURE_CRITICAL);
            }
        }
        lru.evictAll();
    }

    /** Destroys the native cache handle and releases all pinned native {@code GlobalRef} bitmaps. */
    @Override
    public void close() {
        generation.incrementAndGet();
        synchronized (nativeLock) {
            if (nativeHandle != 0L) {
                final long h = nativeHandle;
                nativeHandle = 0L;
                NveNativeImageCache.nativeDestroy(h);
            }
        }
        lru.evictAll();
    }

    static Decoded decodeScaledSync(Context appContext, byte[] inlineBytes, String url, int reqW, int reqH, int fit) {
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

    private static Decoded decoded(Bitmap bitmap, int rawW, int rawH) {
        return bitmap == null ? null : new Decoded(bitmap, rawW, rawH);
    }

    private static Decoded decodeByteArrayScaled(byte[] bytes, int reqW, int reqH, int fit) {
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
        return decoded(BitmapFactory.decodeByteArray(bytes, 0, bytes.length, opts), bounds.outWidth, bounds.outHeight);
    }

    private static Decoded decodeAssetScaled(AssetManager assets, String assetPath, int reqW, int reqH, int fit)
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
            return decoded(BitmapFactory.decodeStream(in2, null, opts), bounds.outWidth, bounds.outHeight);
        }
    }

    private static Decoded decodeFileScaled(String path, int reqW, int reqH, int fit) {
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
        return decoded(BitmapFactory.decodeFile(path, opts), bounds.outWidth, bounds.outHeight);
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

    private static Decoded decodeWithImageDecoder(ImageDecoder.Source source, int reqW, int reqH, int fit)
            throws IOException {
        if (Build.VERSION.SDK_INT < 28) return null;
        final int[] raw = new int[2];
        final Bitmap bitmap = ImageDecoder.decodeBitmap(source, (decoder, info, src) -> {
            decoder.setAllocator(ImageDecoder.ALLOCATOR_SOFTWARE);
            final int rawW = info.getSize().getWidth();
            final int rawH = info.getSize().getHeight();
            raw[0] = rawW;
            raw[1] = rawH;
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
        return decoded(bitmap, raw[0], raw[1]);
    }
}
