package io.github.nativeview.modules.image.compose

import android.content.Context
import android.graphics.Bitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvImmutableBytes
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvResource
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.host.Key64
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.mediafit.MediaFitPlacement
import io.github.nativeview.mediafit.generated.NvMediaFitValues
import io.github.nativeview.modules.image.ImageFraming
import io.github.nativeview.modules.image.ImageSource
import io.github.nativeview.modules.image.NvBitmapCache
import io.github.nativeview.modules.image.NvBitmapDecoder
import io.github.nativeview.modules.image.generated.NvImageTables
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.resume
import kotlin.math.roundToInt

/** Compose-immutable decoded image source copied out of the frame (`nv.res.image_src`). */
@Immutable
sealed interface NvImageSourceData {
    @Immutable
    data class Url(val url: String) : NvImageSourceData

    @Immutable
    data class Encoded(val bytes: NvImmutableBytes) : NvImageSourceData
}

/** Compose-immutable snapshot of an `nv.image` node captured during `NvSceneCapture`. */
@Immutable
data class NvImageSnapshot(
    val source: NvImageSourceData?,
    val framing: MediaFitPlacement.Framing = MediaFitPlacement.Framing.of(NvMediaFitValues.ImageFit.COVER),
    val sampling: Int = NvMediaFitValues.ImageSampling.AUTO,
    val alt: String = "",
    val tint: Int? = null,
    override val resourceId: Int = 0,
) : NvComponentSnapshot

/**
 * Pluggable Jetpack Compose [NvComposeNativeViewComponent] for `nv.image`, sharing
 * [NvBitmapCache] from `packages/modules/image/android`.
 */
class NvImageComposeComponent(
    private val cache: NvBitmapCache = NvBitmapCache.shared(),
) : NvComposeNativeViewComponent {
    override val tableKey: Key64 = NvImageTables.Image.KEY

    override fun onMemoryPressure(level: Int) {
        cache.trimMemory(level)
    }

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NvResourceLookup,
        prev: NvComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NvComponentSnapshot {
        val row = scene.rowOf(table, nodeIndex)
        if (row < 0) return NvImageSnapshot(source = null, resourceId = 0)
        val decoded = NvImageTables.Image.Row.decode(table, row)
        val resId = decoded.src
        val prevImage = prev as? NvImageSnapshot
        val source = if (prevImage != null && prevImage.resourceId == resId && reusable(resId)) {
            prevImage.source
        } else {
            decodeSource(resources.resource(resId))
        }
        val framing = MediaFitPlacement.Framing(
            decoded.fit,
            decoded.positionX,
            decoded.positionY,
            decoded.viewX,
            decoded.viewY,
            decoded.viewW,
            decoded.viewH,
        )
        val alt = if (decoded.altLen > 0) scene.text(table, row, NvImageTables.Image.ALT) else ""
        return NvImageSnapshot(
            source = source,
            framing = framing,
            sampling = decoded.sampling,
            alt = alt,
            tint = decoded.tint,
            resourceId = resId,
        )
    }

    @Composable
    override fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        children: @Composable () -> Unit,
    ) {
        val img = snapshot as? NvImageSnapshot
        val source = img?.source
        if (img == null || source == null) {
            Box(modifier)
            return
        }
        val appContext = LocalContext.current.let { it.applicationContext ?: it }
        val density = LocalDensity.current.density
        // A zoomed-in view box is shown larger than the box, so decode for its displayed size.
        val target = img.framing.decodeTarget(node.width * density, node.height * density)
        val reqW = target[0].roundToInt().coerceAtLeast(0)
        val reqH = target[1].roundToInt().coerceAtLeast(0)
        val fit = img.framing.fit
        val bytes = (source as? NvImageSourceData.Encoded)?.bytes?.bytes
        val url = (source as? NvImageSourceData.Url)?.url
        val key = remember(img.resourceId, source) {
            bytes?.let { NvBitmapCache.encodedKey(img.resourceId, it) } ?: url.orEmpty()
        }
        val resolved = rememberKeyedBitmap(
            key = key,
            bucket = NvBitmapCache.requestedBucket(reqW, reqH, fit),
            fit = fit,
            cache = cache,
            sync = { cache.peekOrDecodeTiny(appContext, key, bytes, url, reqW, reqH, fit) },
            load = { cache.awaitBitmap(appContext, key, bytes, url, reqW, reqH, fit) },
        )
        if (resolved == null) {
            Box(modifier)
            return
        }
        val quality = filterQuality(img.sampling, resolved.width, resolved.height, reqW, reqH)
        val painter = remember(resolved, img.framing, quality) {
            FramedBitmapPainter(resolved, img.framing, quality)
        }
        val colorFilter = img.tint?.let { ColorFilter.tint(Color(Rgba.toArgb(it)), BlendMode.SrcIn) }
        val desc = if (node.semantics.label.isEmpty() && img.alt.isNotEmpty()) img.alt else null
        Image(
            painter = painter,
            contentDescription = desc,
            modifier = modifier,
            contentScale = ContentScale.FillBounds,
            colorFilter = colorFilter,
        )
    }

    private fun decodeSource(res: NvResource?): NvImageSourceData? {
        if (res == null || res.kind != ImageSource.KIND) return null
        val src = try {
            ImageSource.decode(res.bytes)
        } catch (_: RuntimeException) {
            return null
        }
        src.bytes()?.let { return NvImageSourceData.Encoded(NvImmutableBytes(it)) }
        return src.url?.let { NvImageSourceData.Url(it) }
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
    cache: NvBitmapCache,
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
internal suspend fun NvBitmapCache.awaitBitmap(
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

/**
 * Draws a whole bitmap at the shared media-fit placement's `image*` rect, clipped to `dst*`, so
 * fit, position and view box match every other host (`ContentScale` / `Alignment` cannot crop).
 * The natural size is the bitmap's pixel size in `dp`, as on the other hosts.
 */
internal class FramedBitmapPainter(
    private val bitmap: Bitmap,
    private val framing: MediaFitPlacement.Framing,
    private val quality: FilterQuality,
) : Painter() {
    private val hardwareImage: ImageBitmap = bitmap.asImageBitmap()
    private var softwareImage: ImageBitmap? = null
    private var alpha = 1f
    private var colorFilter: ColorFilter? = null

    override val intrinsicSize: Size get() = Size.Unspecified

    override fun applyAlpha(alpha: Float): Boolean {
        this.alpha = alpha
        return true
    }

    override fun applyColorFilter(colorFilter: ColorFilter?): Boolean {
        this.colorFilter = colorFilter
        return true
    }

    private fun resolveForCanvas(hardwareAccelerated: Boolean): ImageBitmap? {
        if (hardwareAccelerated || !NvBitmapDecoder.isHardwareBitmap(bitmap)) return hardwareImage
        val cached = softwareImage
        if (cached != null) return cached
        val converted = NvBitmapDecoder.ensureSoftwareBitmap(bitmap)?.asImageBitmap()
        if (converted != null) softwareImage = converted
        return converted
    }

    override fun DrawScope.onDraw() {
        val image = resolveForCanvas(drawContext.canvas.nativeCanvas.isHardwareAccelerated) ?: return
        val p = MediaFitPlacement.compute(
            0f, 0f, size.width, size.height, image.width * density, image.height * density, framing,
        ) ?: return
        clipRect(p.dstX, p.dstY, p.dstX + p.dstW, p.dstY + p.dstH) {
            withTransform({
                translate(p.imageX, p.imageY)
                scale(p.imageW / image.width, p.imageH / image.height, pivot = Offset.Zero)
            }) {
                drawImage(image, alpha = alpha, colorFilter = colorFilter, filterQuality = quality)
            }
        }
    }
}

internal fun filterQuality(sampling: Int, srcW: Int, srcH: Int, dstW: Int, dstH: Int): FilterQuality {
    val isExact = dstW > 0 && dstH > 0 && srcW == dstW && srcH == dstH
    val isMinifying = dstW > 0 && dstH > 0 && (dstW < srcW || dstH < srcH)
    return when (sampling) {
        NvMediaFitValues.ImageSampling.NEAREST -> FilterQuality.None
        NvMediaFitValues.ImageSampling.LINEAR -> FilterQuality.Low
        NvMediaFitValues.ImageSampling.HIGH -> when {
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
