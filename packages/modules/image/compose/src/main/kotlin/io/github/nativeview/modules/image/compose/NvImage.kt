package io.github.nativeview.modules.image.compose

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import io.github.nativeview.compose.NvImmutableBytes
import io.github.nativeview.mediafit.MediaFitPlacement
import io.github.nativeview.mediafit.generated.NvMediaFitValues
import io.github.nativeview.modules.image.NvBitmapCache
import kotlin.math.roundToInt

/**
 * Standalone Jetpack Compose image component backed by [NvBitmapCache] and shared
 * [MediaFitPlacement] framing (zero NativeView scene or controller required).
 */
@Composable
fun NvImage(
    url: String,
    modifier: Modifier = Modifier,
    alt: String = "",
    fit: Int = NvMediaFitValues.ImageFit.COVER,
    framing: MediaFitPlacement.Framing? = null,
    sampling: Int = NvMediaFitValues.ImageSampling.AUTO,
    tint: Color? = null,
    cache: NvBitmapCache = NvBitmapCache.shared(),
) {
    NvImage(
        source = NvImageSourceData.Url(url),
        modifier = modifier,
        alt = alt,
        framing = framing ?: MediaFitPlacement.Framing.of(fit),
        sampling = sampling,
        tint = tint,
        cache = cache,
    )
}

/** Standalone Jetpack Compose image overload taking inline encoded image bytes. */
@Composable
fun NvImage(
    bytes: ByteArray,
    modifier: Modifier = Modifier,
    alt: String = "",
    fit: Int = NvMediaFitValues.ImageFit.COVER,
    framing: MediaFitPlacement.Framing? = null,
    sampling: Int = NvMediaFitValues.ImageSampling.AUTO,
    tint: Color? = null,
    cache: NvBitmapCache = NvBitmapCache.shared(),
) {
    val immutable = remember(bytes) { NvImmutableBytes(bytes.copyOf()) }
    NvImage(
        source = NvImageSourceData.Encoded(immutable),
        modifier = modifier,
        alt = alt,
        framing = framing ?: MediaFitPlacement.Framing.of(fit),
        sampling = sampling,
        tint = tint,
        cache = cache,
    )
}

/** Standalone Jetpack Compose image overload taking a decoded [NvImageSourceData]. */
@Composable
fun NvImage(
    source: NvImageSourceData,
    modifier: Modifier = Modifier,
    alt: String = "",
    framing: MediaFitPlacement.Framing = MediaFitPlacement.Framing.of(NvMediaFitValues.ImageFit.COVER),
    sampling: Int = NvMediaFitValues.ImageSampling.AUTO,
    tint: Color? = null,
    cache: NvBitmapCache = NvBitmapCache.shared(),
) {
    val appContext = LocalContext.current.let { it.applicationContext ?: it }
    val density = LocalDensity.current.density
    val bytes = (source as? NvImageSourceData.Encoded)?.bytes?.bytes
    val url = (source as? NvImageSourceData.Url)?.url
    val key = remember(source) {
        bytes?.let { NvBitmapCache.encodedKey(0, it) } ?: url.orEmpty()
    }
    val colorFilter = tint?.let { ColorFilter.tint(it, BlendMode.SrcIn) }
    val desc = alt.ifEmpty { null }

    BoxWithConstraints(modifier = modifier) {
        val target = framing.decodeTarget(maxWidth.value * density, maxHeight.value * density)
        val reqW = target[0].roundToInt().coerceAtLeast(0)
        val reqH = target[1].roundToInt().coerceAtLeast(0)
        val fit = framing.fit
        val resolved = rememberKeyedBitmap(
            key = key,
            bucket = NvBitmapCache.requestedBucket(reqW, reqH, fit),
            fit = fit,
            cache = cache,
            sync = { cache.peekOrDecodeTiny(appContext, key, bytes, url, reqW, reqH, fit) },
            load = { cache.awaitBitmap(appContext, key, bytes, url, reqW, reqH, fit) },
        )
        if (resolved != null) {
            val quality = filterQuality(sampling, resolved.width, resolved.height, reqW, reqH)
            val painter = remember(resolved, framing, quality) {
                FramedBitmapPainter(resolved.asImageBitmap(), framing, quality)
            }
            Image(
                painter = painter,
                contentDescription = desc,
                modifier = Modifier.matchParentSize(),
                contentScale = ContentScale.FillBounds,
                colorFilter = colorFilter,
            )
        }
    }
}
