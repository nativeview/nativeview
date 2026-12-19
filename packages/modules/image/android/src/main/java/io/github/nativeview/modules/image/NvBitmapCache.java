package io.github.nativeview.modules.image;

import android.content.ComponentCallbacks2;
import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.os.Handler;
import android.os.Looper;
import android.util.LruCache;

import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.modules.image.generated.NvImageCacheAbi;
import io.github.nativeview.modules.image.generated.NvImageCachePolicy;

import java.nio.ByteBuffer;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.Executor;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicLong;
import java.util.function.Consumer;
import java.util.function.LongSupplier;

/**
 * Thread-safe byte-bounded quantized-LRU {@link Bitmap} cache with off-UI thumbnail decoding
 * ({@link NvBitmapDecoder}), generation-fenced {@link #onTrimMemory(int)} / {@link #onLowMemory()},
 * failed-decode retry backoff ({@link NvImageCachePolicy#FAILED_DECODE_RETRY_MS}), and strict
 * {@code applicationContext}-only background references (zero {@code Activity} leaks).
 *
 * <p>Shared by both retained-mode Android hosts (the View-based {@code android-shell} and the
 * Compose {@code nativeview-image-compose} leaf), which only re-request an image when its node changes.
 * Delivery is decoupled from residency: {@link #lookupOrLoad} hands every current-generation decode
 * to its callbacks even when the bitmap is too large to cache, and calls them with {@code null}
 * ("request again") whenever the request was fenced by a {@link #clear() purge} or deferred by a
 * full queue. A decode that fails delivers nothing (a broken image stays empty) and backs off for
 * {@link NvImageCachePolicy#FAILED_DECODE_RETRY_MS}.
 */
public final class NvBitmapCache implements AutoCloseable {
    static final int SMALL_ICON_NATURAL_THRESHOLD_PX = NvBitmapDecoder.SMALL_ICON_NATURAL_THRESHOLD_PX;
    static final int SYNC_INLINE_DECODE_MAX_BYTES = NvBitmapDecoder.SYNC_INLINE_DECODE_MAX_BYTES;
    private static final int MAX_PENDING_JOBS = NvImageCachePolicy.MAX_PENDING_DECODE_JOBS;
    private static final long FAILED_DECODE_RETRY_MS = NvImageCachePolicy.FAILED_DECODE_RETRY_MS;
    /** Bound on callbacks waiting for queue space (stale ones belong to long-unbound views). */
    private static final int MAX_DEFERRED = 1024;
    private static final long START_NANOS = System.nanoTime();

    private static volatile NvBitmapCache instance;

    public static NvBitmapCache shared() {
        NvBitmapCache local = instance;
        if (local == null) {
            synchronized (NvBitmapCache.class) {
                local = instance;
                if (local == null) {
                    final long eighthHeap = Runtime.getRuntime().maxMemory() / 8L;
                    final int budget = (int) Math.max(
                            4L * 1024L * 1024L,
                            Math.min(eighthHeap, 64L * 1024L * 1024L));
                    local = new NvBitmapCache(budget);
                    instance = local;
                }
            }
        }
        return local;
    }

    private final int maxBytes;
    private final Object nativeLock = new Object();
    private final int[] nativeMeta = new int[3];
    private long nativeHandle;
    private final LruCache<String, Bitmap> lru;
    /**
     * Natural (raw) dimensions per source, from a decode or a header peek: lookups then use the
     * aspect-aware bucket the decoder targets. {@link #UNREADABLE_HEADER} marks inline bytes whose
     * header could not be read, so it is not re-read on every request.
     */
    private final LruCache<String, int[]> dimensions = new LruCache<>(1024);
    /** Monotonic timestamps (ms) of failed decodes keyed by {@code srcKey} for pure-JVM backoff. */
    private final LruCache<String, Long> failedAtMs = new LruCache<>(1024);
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
    private final ExecutorService ownedExecutor;
    private final LongSupplier clockMs;
    private volatile boolean closed;
    private int pendingJobs;
    /** Process-wide {@code ComponentCallbacks2} registration shared by every embedding surface. */
    private ComponentCallbacks2 componentCallbacks;
    private Context componentCallbacksContext;
    private int componentCallbackRefs;

    private static final int[] UNREADABLE_HEADER = new int[0];
    private static final Object NATIVE_BACKOFF_SENTINEL = new Object();

    public NvBitmapCache(int maxBytes) {
        this(maxBytes, null, NvBitmapCache::monotonicNowMs);
    }

    /** A cache decoding on {@code executor} (tests inject a gated one to land purges mid-decode). */
    public NvBitmapCache(int maxBytes, Executor executor) {
        this(maxBytes, executor, NvBitmapCache::monotonicNowMs);
    }

    /** A cache with injectable {@code executor} and monotonic millisecond {@code clockMs} (for deterministic backoff tests). */
    public NvBitmapCache(int maxBytes, Executor executor, LongSupplier clockMs) {
        this.maxBytes = Math.max(64 * 1024, maxBytes);
        this.nativeHandle = NvNativeImageCache.tryCreate(128, this.maxBytes);
        this.lru = new LruCache<String, Bitmap>(this.maxBytes) {
            @Override
            protected int sizeOf(String key, Bitmap value) {
                return Math.max(1, value.getAllocationByteCount());
            }
        };
        if (executor != null) {
            this.ownedExecutor = null;
            this.executor = executor;
        } else {
            this.ownedExecutor = defaultExecutor();
            this.executor = this.ownedExecutor;
        }
        this.clockMs = clockMs != null ? clockMs : NvBitmapCache::monotonicNowMs;
    }

    private static ExecutorService defaultExecutor() {
        final int threads = Math.max(1, Math.min(4, Runtime.getRuntime().availableProcessors() / 2));
        final AtomicInteger idx = new AtomicInteger(0);
        return Executors.newFixedThreadPool(threads, r -> {
            final Thread t = new Thread(r, "nv-img-decode-" + idx.getAndIncrement());
            t.setDaemon(true);
            return t;
        });
    }

    boolean isOwnedExecutorShutdown() {
        return ownedExecutor != null && ownedExecutor.isShutdown();
    }

    static int quantizeBucket(int px) { return NvBitmapDecoder.quantizeBucket(px); }

    /** Cache key of an inline {@code ImageSrc::EncodedBytes} resource. */
    public static String encodedKey(int resource, byte[] bytes) {
        return "nv-res://enc/" + resource + "/" + bytes.length + "/" + Arrays.hashCode(bytes);
    }

    /**
     * Zero-copy cache key of an inline {@code ImageSrc::EncodedBytes} {@link ByteBuffer}, producing
     * the exact same key as {@link #encodedKey(int, byte[])} without copying into a {@code byte[]}.
     */
    public static String encodedKey(int resource, ByteBuffer encoded) {
        final int pos = encoded.position();
        final int lim = encoded.limit();
        int hash = 1;
        for (int i = pos; i < lim; i++) {
            hash = 31 * hash + encoded.get(i);
        }
        return "nv-res://enc/" + resource + "/" + (lim - pos) + "/" + hash;
    }

    public static int requestedBucket(int reqW, int reqH, int fit) { return NvBitmapDecoder.requestedBucket(reqW, reqH, fit); }
    static int computeTargetBucket(int rawW, int rawH, int reqW, int reqH, int fit) { return NvBitmapDecoder.computeTargetBucket(rawW, rawH, reqW, reqH, fit); }
    static int calculateInSampleSize(int rawW, int rawH, int reqW, int reqH) { return NvBitmapDecoder.calculateInSampleSize(rawW, rawH, reqW, reqH); }
    static String bucketKey(String srcKey, int bucketPx) { return bucketPx <= 0 ? srcKey : (srcKey + "#b" + bucketPx); }

    private static final class InFlight {
        final long gen;
        final List<Consumer<Bitmap>> waiters = new ArrayList<>(1);
        InFlight(long gen) { this.gen = gen; }
    }

    /**
     * Full-resolution bitmaps live under the natural {@code srcKey} (they satisfy every size);
     * downscaled ones under the aspect-aware bucket the decoder targeted for {@code reqW x reqH}.
     */
    static String storeKey(String srcKey, NvBitmapDecoder.Decoded decoded, int reqW, int reqH, int fit) {
        return decoded.natural
                ? srcKey
                : bucketKey(srcKey, computeTargetBucket(decoded.rawW, decoded.rawH, reqW, reqH, fit));
    }

    static boolean isTinyEncoded(byte[] bytes) { return NvBitmapDecoder.isTinyEncoded(bytes); }

    int maxBytes() { return maxBytes; }

    private static long monotonicNowMs() { return Math.max(0L, (System.nanoTime() - START_NANOS) / 1_000_000L); }

    private long nowMs() { return Math.max(0L, clockMs.getAsLong()); }

    int sizeBytes() {
        synchronized (nativeLock) {
            if (nativeHandle != 0L) {
                final long[] st = NvNativeImageCache.nativeStats(nativeHandle);
                if (st != null && st.length >= 2) return (int) Math.min(Integer.MAX_VALUE, st[1]);
            }
        }
        return lru.size();
    }

    int entryCount() {
        synchronized (nativeLock) {
            if (nativeHandle != 0L) {
                final long[] st = NvNativeImageCache.nativeStats(nativeHandle);
                if (st != null && st.length >= 1) return (int) Math.min(Integer.MAX_VALUE, st[0]);
            }
        }
        return lru.snapshot().size();
    }

    long currentGeneration() { return generation.get(); }
    int inFlightCount() { synchronized (inflightLock) { return inFlight.size(); } }
    int pendingJobsCount() { synchronized (inflightLock) { return pendingJobs; } }
    int dimensionsCount() { return dimensions.snapshot().size(); }

    private int[] knownDimensions(String srcKey) {
        final int[] dims = dimensions.get(srcKey);
        return dims != null && dims.length == 2 ? dims : null;
    }

    private int neededBucket(String srcKey, int reqW, int reqH, int fit) {
        final int[] dims = knownDimensions(srcKey);
        return dims != null ? computeTargetBucket(dims[0], dims[1], reqW, reqH, fit) : requestedBucket(reqW, reqH, fit);
    }

    /**
     * Probes the native cache once for {@code srcKey} (checking both natural-res hit and failure
     * backoff in one JNI call) and, when {@code bucket > 0}, probes {@code bucketKey}. Reuses
     * {@link #nativeMeta} under {@link #nativeLock} to avoid per-call array allocations.
     */
    private Object probeNative(String srcKey, int bucket) {
        synchronized (nativeLock) {
            if (nativeHandle == 0L) return null;
            final long now = nowMs();
            final Object natHit = NvNativeImageCache.nativeLookup(
                    nativeHandle, srcKey, 0f, 0f, now, nativeMeta);
            final int natStatus = nativeMeta[0];
            if (natStatus == NvImageCacheAbi.IMAGE_LOOKUP_HIT && natHit instanceof Bitmap) {
                return natHit;
            }
            if (natStatus == NvImageCacheAbi.IMAGE_LOOKUP_MISS) {
                NvNativeImageCache.nativeCancel(nativeHandle, srcKey, nativeMeta[1], nativeMeta[2]);
            } else if (natStatus == NvImageCacheAbi.IMAGE_LOOKUP_FAILED_BACKOFF) {
                return NATIVE_BACKOFF_SENTINEL;
            }
            if (bucket > 0) {
                final String bKey = bucketKey(srcKey, bucket);
                final Object bHit = NvNativeImageCache.nativeLookup(
                        nativeHandle, bKey, 0f, 0f, now, nativeMeta);
                final int bStatus = nativeMeta[0];
                if (bStatus == NvImageCacheAbi.IMAGE_LOOKUP_HIT && bHit instanceof Bitmap) {
                    return bHit;
                }
                if (bStatus == NvImageCacheAbi.IMAGE_LOOKUP_MISS) {
                    NvNativeImageCache.nativeCancel(nativeHandle, bKey, nativeMeta[1], nativeMeta[2]);
                }
            }
            return null;
        }
    }

    private boolean isInJvmFailureBackoff(String srcKey) {
        final Long failedAt = failedAtMs.get(srcKey);
        if (failedAt == null) return false;
        if ((nowMs() - failedAt) < FAILED_DECODE_RETRY_MS) return true;
        failedAtMs.remove(srcKey);
        return false;
    }

    private void recordFailure(String srcKey) {
        if (srcKey == null || srcKey.isEmpty()) return;
        final long now = nowMs();
        synchronized (nativeLock) {
            if (nativeHandle != 0L) {
                NvNativeImageCache.nativeLookup(nativeHandle, srcKey, 0f, 0f, now, nativeMeta);
                if (nativeMeta[0] == NvImageCacheAbi.IMAGE_LOOKUP_MISS
                        || nativeMeta[0] == NvImageCacheAbi.IMAGE_LOOKUP_IN_FLIGHT) {
                    NvNativeImageCache.nativeFail(nativeHandle, srcKey, nativeMeta[1], nativeMeta[2], now);
                }
                return;
            }
        }
        failedAtMs.put(srcKey, now);
    }

    public Bitmap getSync(String srcKey, int reqW, int reqH, int fit) {
        if (closed || srcKey == null || srcKey.isEmpty()) return null;
        final int bucket = neededBucket(srcKey, reqW, reqH, fit);
        final Object nativeHit = probeNative(srcKey, bucket);
        if (nativeHit instanceof Bitmap) return (Bitmap) nativeHit;
        final Bitmap nat = lru.get(srcKey);
        if (nat != null) return nat;
        return bucket > 0 ? lru.get(bucketKey(srcKey, bucket)) : null;
    }

    /** Returns {@code true} when {@code bitmap} became resident (never for over-budget bitmaps). */
    boolean put(String key, Bitmap bitmap) {
        if (key == null || key.isEmpty() || bitmap == null || bitmap.getAllocationByteCount() > maxBytes) {
            return false;
        }
        failedAtMs.remove(key);
        synchronized (nativeLock) {
            if (nativeHandle != 0L) {
                final long now = nowMs();
                NvNativeImageCache.nativeLookup(nativeHandle, key, 0f, 0f, now, nativeMeta);
                return NvNativeImageCache.nativeDeliver(
                        nativeHandle,
                        key,
                        nativeMeta[1],
                        nativeMeta[2],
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
     *
     * <p>{@code inlineBytes}, when non-null, is treated as immutable read-only bytes owned by the
     * caller (e.g. freshly decoded from {@link ImageSource#bytes()} or wrapped in
     * {@code NvImmutableBytes}) and is passed to the decode worker without defensive cloning.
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
        if (closed || srcKey == null || srcKey.isEmpty()) return null;
        final int bucket = neededBucket(srcKey, reqW, reqH, fit);
        final Object nativeProbe = probeNative(srcKey, bucket);
        if (nativeProbe == NATIVE_BACKOFF_SENTINEL) return null;
        if (nativeProbe instanceof Bitmap) return (Bitmap) nativeProbe;
        final Bitmap nat = lru.get(srcKey);
        if (nat != null) return nat;
        if (bucket > 0) {
            final Bitmap bucketHit = lru.get(bucketKey(srcKey, bucket));
            if (bucketHit != null) return bucketHit;
        }
        if (isInJvmFailureBackoff(srcKey)) return null;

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
            final NvBitmapDecoder.Decoded decoded = NvBitmapDecoder.decodeScaledSync(appContext, inlineBytes, url, reqW, reqH, fit);
            if (decoded == null) {
                recordFailure(srcKey);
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
        final InFlight owner;
        synchronized (inflightLock) {
            if (closed) return null;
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

        try {
            executor.execute(() -> {
                final NvBitmapDecoder.Decoded decoded = !closed && generation.get() == expectedGen
                        ? NvBitmapDecoder.decodeScaledSync(appContext, inlineBytes, url, reqW, reqH, fit)
                        : null;
                final List<Consumer<Bitmap>> callbacks;
                final List<Consumer<Bitmap>> woken;
                final boolean current;
                final boolean isClosed;
                synchronized (inflightLock) {
                    if (inFlight.get(requestKey) == owner) inFlight.remove(requestKey);
                    callbacks = new ArrayList<>(owner.waiters);
                    owner.waiters.clear();
                    isClosed = closed;
                    if (!isClosed && pendingJobs > 0) pendingJobs--;
                    woken = drainDeferredLocked();
                    current = !isClosed && generation.get() == expectedGen;
                    if (current && decoded != null) {
                        commit(srcKey, decoded, reqW, reqH, fit);
                    } else if (current) {
                        recordFailure(srcKey);
                    }
                }
                if (isClosed) return;
                // Current generation: deliver the bitmap even when it was too large to cache. Fenced:
                // "request again". Failed decode: nothing (stays empty, never loops).
                final Bitmap result = current ? (decoded != null ? decoded.bitmap : null) : null;
                final boolean deliver = !current || decoded != null;
                if (!deliver && woken == null) return;
                mainHandler.post(() -> {
                    if (closed) return;
                    if (deliver) {
                        for (int i = 0; i < callbacks.size(); i++) callbacks.get(i).accept(result);
                    }
                    if (woken != null) {
                        for (int i = 0; i < woken.size(); i++) woken.get(i).accept(null);
                    }
                });
            });
        } catch (RejectedExecutionException rejected) {
            final List<Consumer<Bitmap>> woken;
            synchronized (inflightLock) {
                if (inFlight.get(requestKey) == owner) inFlight.remove(requestKey);
                owner.waiters.clear();
                if (!closed && pendingJobs > 0) pendingJobs--;
                woken = drainDeferredLocked();
            }
            if (woken != null) {
                mainHandler.post(() -> {
                    if (closed) return;
                    for (int i = 0; i < woken.size(); i++) woken.get(i).accept(null);
                });
            }
        }
        return null;
    }

    private List<Consumer<Bitmap>> drainDeferredLocked() {
        if (closed || deferred.isEmpty()) return null;
        final int wake = pendingJobs == 0
                ? deferred.size()
                : Math.min(deferred.size(), MAX_PENDING_JOBS - pendingJobs);
        if (wake <= 0) return null;
        final List<Consumer<Bitmap>> woken = new ArrayList<>(wake);
        for (int i = 0; i < wake; i++) woken.add(deferred.pollLast());
        return woken;
    }

    /** Records natural dimensions and caches {@code decoded} when it fits (residency is optional). */
    private void commit(String srcKey, NvBitmapDecoder.Decoded decoded, int reqW, int reqH, int fit) {
        if (closed) return;
        failedAtMs.remove(srcKey);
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
                    NvBitmapCache.this.onTrimMemory(level);
                }

                @Override
                public void onConfigurationChanged(android.content.res.Configuration newConfig) {}

                @Override
                @SuppressWarnings("deprecation")
                public void onLowMemory() {
                    NvBitmapCache.this.onLowMemory();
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

    /** Trims decoded bitmaps for a canonical {@code NvAbi.MEMORY_PRESSURE_*} level. */
    public void trimMemory(int nvPressureLevel) {
        if (nvPressureLevel == NvAbi.MEMORY_PRESSURE_CRITICAL) {
            clear();
        } else if (nvPressureLevel == NvAbi.MEMORY_PRESSURE_BACKGROUND) {
            synchronized (nativeLock) {
                if (nativeHandle != 0L) {
                    NvNativeImageCache.nativeTrim(nativeHandle, NvAbi.MEMORY_PRESSURE_BACKGROUND);
                }
            }
            lru.trimToSize(maxBytes / 4);
        } else if (nvPressureLevel == NvAbi.MEMORY_PRESSURE_MODERATE) {
            synchronized (nativeLock) {
                if (nativeHandle != 0L) {
                    NvNativeImageCache.nativeTrim(nativeHandle, NvAbi.MEMORY_PRESSURE_MODERATE);
                }
            }
            lru.trimToSize(maxBytes / 2);
        }
    }

    @SuppressWarnings("deprecation")
    public void onTrimMemory(int level) {
        final int mapped = io.github.nativeview.host.RuntimeSurface.mapTrimMemoryLevel(level);
        if (mapped != 0) trimMemory(mapped);
    }

    public void onLowMemory() {
        clear();
    }

    private static final Consumer<Bitmap> PREFETCH_NOOP = ignored -> {};

    /**
     * Quantized lookup/load with an opt-in {@code resizeMultiplier} (clamped to {@code [0.25, 4.0]})
     * for zoomable images requesting higher half-octave buckets than display bounds.
     */
    public Bitmap lookupOrLoadScaled(
            Context context,
            String srcKey,
            byte[] inlineBytes,
            String url,
            int reqW,
            int reqH,
            int fit,
            float resizeMultiplier,
            boolean asyncAllowed,
            Consumer<Bitmap> onReady) {
        final float mult = NvBitmapDecoder.clampResizeMultiplier(resizeMultiplier);
        final int scaledW = reqW > 0 ? Math.max(1, Math.round(reqW * mult)) : reqW;
        final int scaledH = reqH > 0 ? Math.max(1, Math.round(reqH * mult)) : reqH;
        return lookupOrLoad(context, srcKey, inlineBytes, url, scaledW, scaledH, fit, asyncAllowed, onReady);
    }

    /**
     * Enqueues an off-UI prefetch of {@code url} aligned to the exact half-octave decode bucket
     * that {@link #lookupOrLoadScaled} will query, warming both {@link NvDiskImageCache} and the
     * in-memory bitmap LRU.
     */
    public void prefetch(Context context, String url, int reqW, int reqH, int fit, float resizeMultiplier) {
        if (url == null || url.isEmpty()) return;
        lookupOrLoadScaled(context, url, null, url, reqW, reqH, fit, resizeMultiplier, true, PREFETCH_NOOP);
    }

    /** Purges every bitmap and bumps the generation; in-flight decodes of older generations then
     * call their waiters with {@code null} ("request again") instead of a stale bitmap.
     */
    public void clear() {
        generation.incrementAndGet();
        synchronized (nativeLock) {
            if (nativeHandle != 0L) {
                NvNativeImageCache.nativeTrim(nativeHandle, NvAbi.MEMORY_PRESSURE_CRITICAL);
            }
        }
        lru.evictAll();
        dimensions.evictAll();
        failedAtMs.evictAll();
    }

    /**
     * Destroys the native cache handle, releases all pinned native {@code GlobalRef} bitmaps,
     * and shuts down any private decode executor owned by this instance (never a caller-supplied
     * shared executor).
     */
    @Override
    public void close() {
        closed = true;
        generation.incrementAndGet();
        synchronized (nativeLock) {
            if (nativeHandle != 0L) {
                final long h = nativeHandle;
                nativeHandle = 0L;
                NvNativeImageCache.nativeDestroy(h);
            }
        }
        synchronized (inflightLock) {
            inFlight.clear();
            deferred.clear();
            pendingJobs = 0;
        }
        lru.evictAll();
        dimensions.evictAll();
        failedAtMs.evictAll();
        if (ownedExecutor != null) {
            ownedExecutor.shutdownNow();
        }
    }
}
