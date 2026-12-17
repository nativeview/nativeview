package io.github.nativeview.mediafit.example

import io.github.nativeview.mediafit.MediaFitPlacement
import io.github.nativeview.mediafit.generated.NvMediaFitValues
import java.util.Locale

enum class FitPreset(val label: String, val value: Int) {
    Cover("Cover", NvMediaFitValues.ImageFit.COVER),
    Contain("Contain", NvMediaFitValues.ImageFit.CONTAIN),
    Fill("Fill", NvMediaFitValues.ImageFit.FILL),
    None("None", NvMediaFitValues.ImageFit.NONE),
    ScaleDown("ScaleDown", NvMediaFitValues.ImageFit.SCALE_DOWN),
}

enum class SamplingPreset(val label: String, val value: Int) {
    Auto("Auto", NvMediaFitValues.ImageSampling.AUTO),
    Nearest("Nearest", NvMediaFitValues.ImageSampling.NEAREST),
    Linear("Linear", NvMediaFitValues.ImageSampling.LINEAR),
    High("High", NvMediaFitValues.ImageSampling.HIGH),
}

enum class SourcePreset(val label: String, val width: Int, val height: Int) {
    Landscape16x9("16:9 640x360", 640, 360),
    Portrait9x16("9:16 360x640", 360, 640),
    Small96("Small 96x96", 96, 96),
}

enum class ContainerPreset(val label: String, val width: Int, val height: Int) {
    Wide("Wide 340x192", 340, 192),
    Square("Square 220x220", 220, 220),
    Tall("Tall 180x260", 180, 260),
}

enum class MaxEdgePreset(val label: String, val maxEdge: Int) {
    Full("Full", 0),
    Cap256("256px", 256),
    Cap128("128px", 128),
}

data class ShowcaseState(
    val fit: FitPreset = FitPreset.Cover,
    val sampling: SamplingPreset = SamplingPreset.Auto,
    val source: SourcePreset = SourcePreset.Landscape16x9,
    val container: ContainerPreset = ContainerPreset.Wide,
    val maxEdge: MaxEdgePreset = MaxEdgePreset.Full,
) {
    fun evaluate(): FitEvaluation {
        val decoded = MediaFitPlacement.computeScaledDimensions(
            source.width,
            source.height,
            maxEdge.maxEdge,
        )
        val containerW = container.width.toFloat()
        val containerH = container.height.toFloat()
        val placement = MediaFitPlacement.computeScaled(
            0f,
            0f,
            containerW,
            containerH,
            source.width,
            source.height,
            decoded.width,
            decoded.height,
            MediaFitPlacement.Framing.of(fit.value),
        )
        val unclipped = placement?.let { UnclippedRect(it.imageX, it.imageY, it.imageW, it.imageH) }
        val samplingFlags = if (placement != null) {
            MediaFitPlacement.computeMatrixSamplingFlags(
                placement.srcW,
                placement.srcH,
                placement.dstW,
                placement.dstH,
            )
        } else {
            MediaFitPlacement.SamplingFlags(false, false)
        }
        val resolvedSampling = MediaFitPlacement.resolveSamplingMode(
            sampling.value,
            samplingFlags.isExact,
            samplingFlags.isMinifying,
        )
        return FitEvaluation(
            state = this,
            decodedWidth = decoded.width,
            decodedHeight = decoded.height,
            placement = placement,
            unclipped = unclipped,
            resolvedSampling = resolvedSampling,
            isExact = samplingFlags.isExact,
            isMinifying = samplingFlags.isMinifying,
        )
    }
}

/** The whole image's rectangle, unclipped (`MediaFitPlacement.Placement.image*`). */
data class UnclippedRect(val x: Float, val y: Float, val w: Float, val h: Float)

data class FitEvaluation(
    val state: ShowcaseState,
    val decodedWidth: Int,
    val decodedHeight: Int,
    val placement: MediaFitPlacement.Placement?,
    val unclipped: UnclippedRect?,
    val resolvedSampling: MediaFitPlacement.ResolvedSampling,
    val isExact: Boolean,
    val isMinifying: Boolean,
) {
    /**
     * Android [android.graphics.Canvas.drawBitmap] supports nearest (`isFilterBitmap = false`),
     * bilinear (`isFilterBitmap = true`), and trilinear mipmapping (`isFilterBitmap = true` with
     * `Bitmap.setHasMipMap(true)`). [MediaFitPlacement.ResolvedSampling.CUBIC] maps to bilinear
     * filtering (`isFilterBitmap = true`, `hasMipMap = false`).
     */
    val filterBitmap: Boolean
        get() = resolvedSampling != MediaFitPlacement.ResolvedSampling.NEAREST

    val hasMipMap: Boolean
        get() = resolvedSampling == MediaFitPlacement.ResolvedSampling.TRILINEAR

    fun summaryLine(): String =
        "fit=${state.fit.label}(${state.fit.value}) · sampling=${state.sampling.label}(${state.sampling.value}) -> ${resolvedSampling.name} · src=${state.source.label} · box=${state.container.label} · cap=${state.maxEdge.label}"

    fun telemetryText(): String {
        val p = placement
        val u = unclipped
        val placementLine = if (p != null) {
            String.format(
                Locale.US,
                "src(%.1f, %.1f, %.1fx%.1f) -> dst(%.1f, %.1f, %.1fx%.1f)",
                p.srcX,
                p.srcY,
                p.srcW,
                p.srcH,
                p.dstX,
                p.dstY,
                p.dstW,
                p.dstH,
            )
        } else {
            "placement=null"
        }
        val unclippedLine = if (u != null) {
            String.format(
                Locale.US,
                "unclipped(%.1f, %.1f, %.1fx%.1f)",
                u.x,
                u.y,
                u.w,
                u.h,
            )
        } else {
            "unclipped=null"
        }
        return buildString {
            append("Decoded: ").append(decodedWidth).append('x').append(decodedHeight)
            append(" (nat ").append(state.source.width).append('x').append(state.source.height)
            append(", cap=").append(state.maxEdge.label).append(")\n")
            append(placementLine).append('\n')
            append(unclippedLine).append('\n')
            append("Sampling: ").append(state.sampling.label)
            append(" -> ").append(resolvedSampling.name)
            append(" | filterBitmap=").append(filterBitmap)
            append(" | mipMap=").append(hasMipMap)
            if (resolvedSampling == MediaFitPlacement.ResolvedSampling.CUBIC) {
                append(" (Canvas.drawBitmap bilinear fallback)")
            }
            append(" | exact=").append(isExact)
            append(" | minifying=").append(isMinifying)
        }
    }
}
