package dev.nve.modules.image.compose

import android.content.Context
import android.graphics.Bitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import dev.nve.compose.NveComponentSnapshot
import dev.nve.compose.NveComposeNativeViewComponent
import dev.nve.compose.NveImmutableBytes
import dev.nve.compose.NveNode
import dev.nve.compose.NveResource
import dev.nve.compose.NveResourceLookup
import dev.nve.host.Key64
import dev.nve.host.Rgba
import dev.nve.host.SceneReader
import dev.nve.host.TableReader
import dev.nve.mediafit.generated.NveMediaFitValues
import dev.nve.modules.image.ImageSource
import dev.nve.modules.image.NveBitmapCache
import dev.nve.modules.image.generated.NveImageTables
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.resume
import kotlin.math.roundToInt

/** Compose-immutable decoded image source copied out of the frame (`nve.res.image_src`). */
@Immutable
sealed interface NveImageSourceData {
    @Immutable
    data class Url(val url: String) : NveImageSourceData

    @Immutable
    data class Encoded(val bytes: NveImmutableBytes) : NveImageSourceData
}

/** Compose-immutable snapshot of an `nve.image` node captured during `NveSceneCapture`. */
@Immutable
data class NveImageSnapshot(
    val source: NveImageSourceData?,
    val fit: Int = NveMediaFitValues.ImageFit.COVER,
    val sampling: Int = NveMediaFitValues.ImageSampling.AUTO,
    val alt: String = "",
    val tint: Int? = null,
    override val resourceId: Int = 0,
) : NveComponentSnapshot

/**
 * Pluggable Jetpack Compose [NveComposeNativeViewComponent] for `nve.image`, sharing
 * [NveBitmapCache] from `packages/modules/image/android`.
 */
class NveImageComposeComponent(
    private val cache: NveBitmapCache = NveBitmapCache.shared(),
) : NveComposeNativeViewComponent {
    override val tableKey: Key64 = NveImageTables.Image.KEY

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NveResourceLookup,
        prev: NveComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NveComponentSnapshot {
        val row = scene.rowOf(table, nodeIndex)
        if (row < 0) return NveImageSnapshot(source = null, resourceId = 0)
        val resId = table.u32(row, NveImageTables.Image.SRC)
        val prevImage = prev as? NveImageSnapshot
        val source = if (prevImage != null && prevImage.resourceId == resId && reusable(resId)) {
            prevImage.source
        } else {
            decodeSource(resources.resource(resId))
        }
        val fit = table.u32(row, NveImageTables.Image.FIT)
        val sampling = table.u32(row, NveImageTables.Image.SAMPLING)
        val alt = scene.text(table, row, NveImageTables.Image.ALT)
        val tint = if (table.isPresent(row, NveImageTables.Image.TINT)) {
            table.color(row, NveImageTables.Image.TINT)
        } else {
            null
        }
        return NveImageSnapshot(
            source = source,
            fit = fit,
            sampling = sampling,
            alt = alt,
            tint = tint,
            resourceId = resId,
        )
    }

    @Composable
    override fun Content(
        node: NveNode,
        snapshot: NveComponentSnapshot,
        modifier: Modifier,
        children: @Composable () -> Unit,
    ) {
        val img = snapshot as? NveImageSnapshot
        val source = img?.source
        if (img == null || source == null) {
            Box(modifier)
            return
        }
        val appContext = LocalContext.current.let { it.applicationContext ?: it }
        DisposableEffect(appContext, cache) {
            val unregister = cache.registerComponentCallbacks(appContext)
            onDispose { unregister.run() }
        }
        val density = LocalDensity.current.density
        val reqW = (node.width * density).roundToInt().coerceAtLeast(0)
        val reqH = (node.height * density).roundToInt().coerceAtLeast(0)
        val fit = img.fit
        val bytes = (source as? NveImageSourceData.Encoded)?.bytes?.bytes
        val url = (source as? NveImageSourceData.Url)?.url
        val key = remember(img.resourceId, source) {
            bytes?.let { NveBitmapCache.encodedKey(img.resourceId, it) } ?: url.orEmpty()
        }
        val resolved = rememberKeyedBitmap(
            key = key,
            bucket = NveBitmapCache.requestedBucket(reqW, reqH, fit),
            fit = fit,
            cache = cache,
            sync = { cache.peekOrDecodeTiny(appContext, key, bytes, url, reqW, reqH, fit) },
            load = { cache.awaitBitmap(appContext, key, bytes, url, reqW, reqH, fit) },
        )
        if (resolved == null) {
            Box(modifier)
            return
        }
        val imageBitmap = remember(resolved) { resolved.asImageBitmap() }
        val colorFilter = img.tint?.let { ColorFilter.tint(Color(Rgba.toArgb(it)), BlendMode.SrcIn) }
        val desc = if (node.semantics.label.isEmpty() && img.alt.isNotEmpty()) img.alt else null
        Image(
            bitmap = imageBitmap,
            contentDescription = desc,
            modifier = modifier,
            contentScale = contentScale(fit),
            colorFilter = colorFilter,
            filterQuality = filterQuality(img.sampling, resolved.width, resolved.height, reqW, reqH),
        )
    }

    private fun decodeSource(res: NveResource?): NveImageSourceData? {
        if (res == null || res.kind != ImageSource.KIND) return null
        val src = try {
            ImageSource.decode(res.bytes)
        } catch (_: RuntimeException) {
            return null
        }
        src.bytes()?.let { return NveImageSourceData.Encoded(NveImmutableBytes(it)) }
        return src.url?.let { NveImageSourceData.Url(it) }
    }
}

/**
 * Bitmap for `(key, bucket)`: the synchronous cache hit / tiny decode when available, else the
 * async [load] result. A new `key` (another `src` / resource) never shows the previous image, while
 * a same-key bucket upgrade keeps drawing the last bitmap as a placeholder until the sharper one lands.
 */
@Composable
internal fun rememberKeyedBitmap(
    key: String,
    bucket: Int,
    fit: Int,
    cache: NveBitmapCache,
    sync: () -> Bitmap?,
    load: suspend () -> Bitmap?,
): Bitmap? {
    val initial = remember(key, bucket, fit, cache) { sync() }
    val latest by produceState<Pair<String, Bitmap?>?>(initialValue = null, key, bucket, fit, cache) {
        value = key to (initial ?: load())
    }
    return initial ?: latest?.takeIf { it.first == key }?.second
}

/**
 * Suspends until the shared cache delivers this request's bitmap, re-requesting on its `null`
 * "request again" signal (fenced by a memory trim, or deferred by a full queue). A failed decode
 * never delivers, so the image stays empty until the composable leaves or its key changes.
 */
internal suspend fun NveBitmapCache.awaitBitmap(
    context: Context,
    key: String,
    bytes: ByteArray?,
    url: String?,
    reqW: Int,
    reqH: Int,
    fit: Int,
): Bitmap {
    while (true) {
        val delivered = suspendCancellableCoroutine<Bitmap?> { cont ->
            val immediate = lookupOrLoad(context, key, bytes, url, reqW, reqH, fit, true) { bitmap ->
                if (cont.isActive) cont.resume(bitmap)
            }
            if (immediate != null && cont.isActive) cont.resume(immediate)
        }
        if (delivered != null) return delivered
    }
}

internal fun contentScale(fit: Int): ContentScale = when (fit) {
    NveMediaFitValues.ImageFit.CONTAIN -> ContentScale.Fit
    NveMediaFitValues.ImageFit.FILL -> ContentScale.FillBounds
    NveMediaFitValues.ImageFit.NONE -> ContentScale.None
    NveMediaFitValues.ImageFit.SCALE_DOWN -> ContentScale.Inside
    else -> ContentScale.Crop
}

internal fun filterQuality(sampling: Int, srcW: Int, srcH: Int, dstW: Int, dstH: Int): FilterQuality {
    val isExact = dstW > 0 && dstH > 0 && srcW == dstW && srcH == dstH
    val isMinifying = dstW > 0 && dstH > 0 && (dstW < srcW || dstH < srcH)
    return when (sampling) {
        NveMediaFitValues.ImageSampling.NEAREST -> FilterQuality.None
        NveMediaFitValues.ImageSampling.LINEAR -> FilterQuality.Low
        NveMediaFitValues.ImageSampling.HIGH -> when {
            isExact -> FilterQuality.None
            isMinifying -> FilterQuality.Medium
            else -> FilterQuality.High
        }
        else -> when {
            dstW <= 0 || dstH <= 0 -> FilterQuality.Medium
            isExact -> FilterQuality.None
            isMinifying -> FilterQuality.Medium
            else -> FilterQuality.Low
        }
    }
}
