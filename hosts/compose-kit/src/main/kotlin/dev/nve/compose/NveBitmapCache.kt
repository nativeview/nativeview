package dev.nve.compose

import android.content.ComponentCallbacks2
import android.content.Context
import android.content.res.AssetManager
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.os.Build
import android.util.LruCache
import dev.nve.host.generated.NveTables
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.withContext
import java.io.File
import java.nio.ByteBuffer
import java.util.concurrent.atomic.AtomicLong
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * Bounded quantized-LRU [Bitmap] cache backing Compose [NveImageContent] with off-UI decoding,
 * `ImageDecoder` (`ByteBuffer.wrap` for API 28-30 compat) + reopened-`AssetInputStream`
 * `BitmapFactory` fallback, generation-fenced memory-pressure trimming, and `applicationContext`
 * `ComponentCallbacks2` registration.
 */
object NveBitmapCache {
    const val SMALL_ICON_NATURAL_THRESHOLD_PX: Int = 256
    const val SYNC_INLINE_DECODE_MAX_BYTES: Int = 4096

    private val DECODE_BUCKETS = intArrayOf(
        32, 64, 96, 128, 192, 256, 384, 512, 768, 1024, 1536, 2048, 4096,
    )

    @OptIn(ExperimentalCoroutinesApi::class)
    private val decodeDispatcher = Dispatchers.IO.limitedParallelism(4)

    internal val defaultStore: NveBitmapCacheStore = NveBitmapCacheStore(defaultBudgetBytes())

    private fun defaultBudgetBytes(): Int {
        val eighthHeap = Runtime.getRuntime().maxMemory() / 8L
        return max(4L * 1024L * 1024L, min(eighthHeap, 64L * 1024L * 1024L)).toInt()
    }

    fun quantizeBucket(px: Int): Int {
        if (px <= 0) return 0
        for (b in DECODE_BUCKETS) {
            if (px <= b) return b
        }
        return 0
    }

    fun requestedBucket(reqW: Int, reqH: Int, fit: Int): Int {
        if (fit == NveTables.Values.ImageFit.NONE || reqW <= 0 || reqH <= 0) return 0
        return quantizeBucket(max(reqW, reqH))
    }

    fun computeTargetBucket(rawW: Int, rawH: Int, reqW: Int, reqH: Int, fit: Int): Int {
        if (rawW <= 0 || rawH <= 0) return 0
        val natMax = max(rawW, rawH)
        if (natMax <= SMALL_ICON_NATURAL_THRESHOLD_PX || fit == NveTables.Values.ImageFit.NONE) return 0
        if (reqW <= 0 || reqH <= 0) return 0
        val sx = reqW.toFloat() / rawW.toFloat()
        val sy = reqH.toFloat() / rawH.toFloat()
        val scale = if (fit == NveTables.Values.ImageFit.COVER || fit == NveTables.Values.ImageFit.FILL) {
            max(sx, sy)
        } else {
            min(sx, sy)
        }
        if (!scale.isFinite() || scale >= 1f) return 0
        val needed = ceil(max(1f, natMax * scale)).toInt()
        return if (needed >= natMax) 0 else quantizeBucket(needed)
    }

    /** Power-of-two `inSampleSize` skipping small icons (`<= 256px`). */
    fun calculateInSampleSize(rawW: Int, rawH: Int, reqW: Int, reqH: Int): Int {
        if (rawW <= 0 || rawH <= 0 || reqW <= 0 || reqH <= 0) return 1
        if (max(rawW, rawH) <= SMALL_ICON_NATURAL_THRESHOLD_PX) return 1
        var sample = 1
        while ((rawW / (sample * 2)) >= reqW && (rawH / (sample * 2)) >= reqH) {
            sample *= 2
        }
        return sample
    }

    /** A decoded bitmap plus whether it holds the full natural resolution (orientation-agnostic). */
    internal class Decoded(val bitmap: Bitmap, rawW: Int, rawH: Int) {
        val isNatural: Boolean = rawW > 0 && rawH > 0 &&
            max(bitmap.width, bitmap.height) >= max(rawW, rawH) &&
            min(bitmap.width, bitmap.height) >= min(rawW, rawH)
    }

    /** `<= 4 KiB` AND header max edge `<= 256 px`: safe to decode synchronously on first hit. */
    fun isTinyEncoded(bytes: ByteArray): Boolean {
        if (bytes.size > SYNC_INLINE_DECODE_MAX_BYTES) return false
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        return max(bounds.outWidth, bounds.outHeight) <= SMALL_ICON_NATURAL_THRESHOLD_PX
    }

    fun cacheKey(image: NveImage, resourceId: Int): String = when (image) {
        is NveImage.Url -> image.url
        is NveImage.Encoded -> {
            val h = image.bytes.contentHashCode()
            "nve-res://enc/$resourceId/${image.bytes.size}/$h"
        }
    }

    fun getSync(key: String, reqW: Int, reqH: Int, fit: Int): Bitmap? =
        defaultStore.getSync(key, reqW, reqH, fit)

    /**
     * Seeds the first frame synchronously when already cached OR when the inline encoded payload
     * is tiny ([isTinyEncoded]), preventing blank flashes on scroll / recomposition.
     */
    fun getSyncOrDecodeTiny(
        context: Context,
        image: NveImage,
        resourceId: Int,
        reqW: Int,
        reqH: Int,
        fit: Int,
    ): Bitmap? {
        val key = cacheKey(image, resourceId)
        defaultStore.getSync(key, reqW, reqH, fit)?.let { return it }
        if (image is NveImage.Encoded && isTinyEncoded(image.bytes)) {
            val appContext = context.applicationContext ?: context
            val decoded = decodeScaledSync(appContext, image, reqW, reqH, fit) ?: return null
            defaultStore.putForBucket(key, decoded, requestedBucket(reqW, reqH, fit))
            return decoded.bitmap
        }
        return null
    }

    /** Off-UI target-size quantized decode on `Dispatchers.IO.limitedParallelism(4)` with generation fence. */
    suspend fun load(
        context: Context,
        image: NveImage,
        resourceId: Int,
        reqW: Int,
        reqH: Int,
        fit: Int,
    ): Bitmap? {
        val key = cacheKey(image, resourceId)
        defaultStore.getSync(key, reqW, reqH, fit)?.let { return it }
        val appContext = context.applicationContext ?: context
        val expectedGen = defaultStore.currentGeneration()
        val bucket = requestedBucket(reqW, reqH, fit)
        val decoded = withContext(decodeDispatcher) {
            if (defaultStore.currentGeneration() != expectedGen) return@withContext null
            decodeScaledSync(appContext, image, reqW, reqH, fit)
        }
        if (decoded != null && defaultStore.currentGeneration() == expectedGen) {
            defaultStore.putForBucket(key, decoded, bucket)
        }
        return decoded?.bitmap
    }

    fun onTrimMemory(level: Int) = defaultStore.onTrimMemory(level)

    fun onLowMemory() = defaultStore.onLowMemory()

    fun clear() = defaultStore.clear()

    /**
     * Registers a `ComponentCallbacks2` listener on `context.applicationContext` (never an
     * `Activity`!) so embedded Compose library consumers get OS trimming even without
     * [NveHostActivity]. Returns an idempotent unregister lambda for `DisposableEffect.onDispose`.
     */
    fun registerComponentCallbacks(context: Context): () -> Unit {
        val appContext = context.applicationContext ?: context
        val callbacks = object : ComponentCallbacks2 {
            override fun onTrimMemory(level: Int) {
                this@NveBitmapCache.onTrimMemory(level)
            }

            override fun onConfigurationChanged(newConfig: Configuration) = Unit

            @Deprecated("Deprecated in Android API 34")
            override fun onLowMemory() {
                this@NveBitmapCache.onLowMemory()
            }
        }
        appContext.registerComponentCallbacks(callbacks)
        return { appContext.unregisterComponentCallbacks(callbacks) }
    }

    internal fun decodeScaledSync(
        appContext: Context,
        image: NveImage,
        reqW: Int,
        reqH: Int,
        fit: Int,
    ): Decoded? = try {
        when (image) {
            is NveImage.Encoded -> decodeByteArrayScaled(image.bytes, reqW, reqH, fit)
            is NveImage.Url -> {
                val url = image.url
                when {
                    url.startsWith("asset://") ->
                        decodeAssetScaled(appContext.assets, url.removePrefix("asset://"), reqW, reqH, fit)
                    url.startsWith("file://") ->
                        decodeFileScaled(url.removePrefix("file://"), reqW, reqH, fit)
                    else -> null
                }
            }
        }
    } catch (_: Exception) {
        null
    }

    private fun decoded(bitmap: Bitmap?, rawW: Int, rawH: Int): Decoded? = bitmap?.let { Decoded(it, rawW, rawH) }

    private fun decodeByteArrayScaled(bytes: ByteArray, reqW: Int, reqH: Int, fit: Int): Decoded? {
        if (bytes.isEmpty()) return null
        if (Build.VERSION.SDK_INT >= 28) {
            try {
                // `ByteBuffer.wrap` is API 28+ (`byte[]` overload is API 31+).
                val source = ImageDecoder.createSource(ByteBuffer.wrap(bytes))
                return decodeWithImageDecoder(source, reqW, reqH, fit)
            } catch (_: Throwable) {
                // Fall back to two-pass BitmapFactory.
            }
        }
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        val opts = buildSampleOptions(bounds.outWidth, bounds.outHeight, reqW, reqH, fit)
        return decoded(BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts), bounds.outWidth, bounds.outHeight)
    }

    private fun decodeAssetScaled(
        assets: AssetManager,
        assetPath: String,
        reqW: Int,
        reqH: Int,
        fit: Int,
    ): Decoded? {
        if (Build.VERSION.SDK_INT >= 28) {
            try {
                val source = ImageDecoder.createSource(assets, assetPath)
                return decodeWithImageDecoder(source, reqW, reqH, fit)
            } catch (_: Throwable) {
                // Fall back to reopened AssetInputStream two-pass BitmapFactory.
            }
        }
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        assets.open(assetPath).use { BitmapFactory.decodeStream(it, null, bounds) }
        val opts = buildSampleOptions(bounds.outWidth, bounds.outHeight, reqW, reqH, fit)
        // Always reopen AssetInputStream between passes (`reset()` is unsupported on compressed assets).
        return decoded(
            assets.open(assetPath).use { BitmapFactory.decodeStream(it, null, opts) },
            bounds.outWidth,
            bounds.outHeight,
        )
    }

    private fun decodeFileScaled(path: String, reqW: Int, reqH: Int, fit: Int): Decoded? {
        if (Build.VERSION.SDK_INT >= 28) {
            try {
                val source = ImageDecoder.createSource(File(path))
                return decodeWithImageDecoder(source, reqW, reqH, fit)
            } catch (_: Throwable) {
                // Fall back to two-pass BitmapFactory.
            }
        }
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(path, bounds)
        val opts = buildSampleOptions(bounds.outWidth, bounds.outHeight, reqW, reqH, fit)
        return decoded(BitmapFactory.decodeFile(path, opts), bounds.outWidth, bounds.outHeight)
    }

    private fun buildSampleOptions(
        rawW: Int,
        rawH: Int,
        reqW: Int,
        reqH: Int,
        fit: Int,
    ): BitmapFactory.Options {
        val opts = BitmapFactory.Options()
        val bucket = computeTargetBucket(rawW, rawH, reqW, reqH, fit)
        if (bucket > 0 && rawW > 0 && rawH > 0) {
            val maxDim = max(rawW, rawH)
            val scaledW = max(1, (rawW.toDouble() * bucket / maxDim).roundToInt())
            val scaledH = max(1, (rawH.toDouble() * bucket / maxDim).roundToInt())
            opts.inSampleSize = calculateInSampleSize(rawW, rawH, scaledW, scaledH)
        }
        return opts
    }

    private fun decodeWithImageDecoder(
        source: ImageDecoder.Source,
        reqW: Int,
        reqH: Int,
        fit: Int,
    ): Decoded? {
        if (Build.VERSION.SDK_INT < 28) return null
        var rawW = 0
        var rawH = 0
        val bitmap = ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            rawW = info.size.width
            rawH = info.size.height
            val bucket = computeTargetBucket(rawW, rawH, reqW, reqH, fit)
            if (bucket > 0 && rawW > 0 && rawH > 0) {
                val maxDim = max(rawW, rawH)
                if (bucket < maxDim) {
                    val dstW = max(1, (rawW.toDouble() * bucket / maxDim).roundToInt())
                    val dstH = max(1, (rawH.toDouble() * bucket / maxDim).roundToInt())
                    decoder.setTargetSize(dstW, dstH)
                }
            }
        }
        return decoded(bitmap, rawW, rawH)
    }
}

internal class NveBitmapCacheStore(maxBytesBudget: Int) {
    val maxBytes: Int = max(64 * 1024, maxBytesBudget)
    private val generation = AtomicLong(1L)
    private val lru = object : LruCache<String, Bitmap>(maxBytes) {
        override fun sizeOf(key: String, value: Bitmap): Int = max(1, value.allocationByteCount)
    }

    fun sizeBytes(): Int = lru.size()

    fun entryCount(): Int = lru.snapshot().size

    fun currentGeneration(): Long = generation.get()

    fun getSync(srcKey: String, reqW: Int, reqH: Int, fit: Int): Bitmap? {
        if (srcKey.isEmpty()) return null
        lru.get(srcKey)?.let { return it }
        val bucket = NveBitmapCache.requestedBucket(reqW, reqH, fit)
        if (bucket > 0) {
            lru.get("$srcKey#b$bucket")?.let { return it }
        }
        return null
    }

    /**
     * Stores [decoded] under the natural `srcKey` only when it is full resolution (it satisfies
     * every size); downscaled bitmaps stay under their bucket key. Returns `true` when resident.
     */
    fun putForBucket(srcKey: String, decoded: NveBitmapCache.Decoded, bucket: Int): Boolean {
        val bitmap = decoded.bitmap
        if (srcKey.isEmpty() || bitmap.allocationByteCount > maxBytes) return false
        lru.put(if (decoded.isNatural || bucket <= 0) srcKey else "$srcKey#b$bucket", bitmap)
        return true
    }

    @Suppress("DEPRECATION")
    fun onTrimMemory(level: Int) {
        when {
            level >= ComponentCallbacks2.TRIM_MEMORY_COMPLETE ||
                level == ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL -> clear()
            level >= ComponentCallbacks2.TRIM_MEMORY_BACKGROUND -> lru.trimToSize(maxBytes / 4)
            level >= ComponentCallbacks2.TRIM_MEMORY_RUNNING_MODERATE ||
                level == ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN -> lru.trimToSize(maxBytes / 2)
        }
    }

    fun onLowMemory() = clear()

    fun clear() {
        generation.incrementAndGet()
        lru.evictAll()
    }
}
