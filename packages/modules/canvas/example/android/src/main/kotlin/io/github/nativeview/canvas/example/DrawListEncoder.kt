package io.github.nativeview.canvas.example

import io.github.nativeview.modules.canvas.DrawList
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sin

/** Encoded flat-word `nv.res.draw_list` buffer plus its summary metrics. */
data class EncodedDrawList(
    val bytes: ByteArray,
    val metrics: DrawListMetrics,
)

/** Flat little-endian `u32`-word `nv.res.draw_list` encoder using single-source [DrawList] opcodes. */
class DrawListEncoder {
    private val out = ByteArrayOutputStream(512)
    private val scratch = ByteArray(4)
    private var opCount = 0

    init {
        u32(0)
    }

    private fun u32(v: Int) {
        scratch[0] = (v and 0xFF).toByte()
        scratch[1] = ((v ushr 8) and 0xFF).toByte()
        scratch[2] = ((v ushr 16) and 0xFF).toByte()
        scratch[3] = ((v ushr 24) and 0xFF).toByte()
        out.write(scratch)
    }

    private fun f32(v: Float) {
        u32(java.lang.Float.floatToRawIntBits(if (v.isFinite()) v else 0f))
    }

    fun clear(rgba: Int) {
        u32(DrawList.OP_CLEAR)
        u32(rgba)
        opCount++
    }

    fun fillRect(x: Float, y: Float, w: Float, h: Float, rgba: Int) {
        u32(DrawList.OP_FILL_RECT)
        f32(x)
        f32(y)
        f32(w)
        f32(h)
        u32(rgba)
        opCount++
    }

    fun fillRoundedRect(x: Float, y: Float, w: Float, h: Float, radius: Float, rgba: Int) {
        u32(DrawList.OP_FILL_ROUNDED_RECT)
        f32(x)
        f32(y)
        f32(w)
        f32(h)
        f32(max(0f, radius))
        u32(rgba)
        opCount++
    }

    fun fillCircle(cx: Float, cy: Float, radius: Float, rgba: Int) {
        u32(DrawList.OP_FILL_CIRCLE)
        f32(cx)
        f32(cy)
        f32(max(0f, radius))
        u32(rgba)
        opCount++
    }

    fun strokeLine(x0: Float, y0: Float, x1: Float, y1: Float, width: Float, rgba: Int) {
        u32(DrawList.OP_STROKE_LINE)
        f32(x0)
        f32(y0)
        f32(x1)
        f32(y1)
        f32(max(0f, width))
        u32(rgba)
        opCount++
    }

    fun strokePolyline(points: List<Pair<Float, Float>>, width: Float, rgba: Int) {
        u32(DrawList.OP_STROKE_POLYLINE)
        f32(max(0f, width))
        u32(rgba)
        u32(points.size)
        for ((px, py) in points) {
            f32(px)
            f32(py)
        }
        opCount++
    }

    fun clipRect(x: Float, y: Float, w: Float, h: Float) {
        u32(DrawList.OP_CLIP_RECT)
        f32(x)
        f32(y)
        f32(w)
        f32(h)
        opCount++
    }

    fun restoreClip() {
        u32(DrawList.OP_RESTORE_CLIP)
        opCount++
    }

    fun finish(): EncodedDrawList {
        val bytes = out.toByteArray()
        ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN).putInt(0, opCount)
        val validationError = DrawList.validate(bytes)
        check(validationError == null) { "Encoded draw list failed validation: $validationError" }
        return EncodedDrawList(
            bytes = bytes,
            metrics = DrawListMetrics(
                opCount = opCount,
                wordCount = bytes.size / 4,
                byteCount = bytes.size,
            ),
        )
    }
}

/** Encodes the active [ShowcaseScene] for [config] at logical size `widthDp x heightDp`. */
object ShowcaseScenes {
    fun encode(config: ShowcaseConfig, widthDp: Float, heightDp: Float): EncodedDrawList {
        val w = max(1f, if (widthDp.isFinite() && widthDp > 0f) widthDp else StageHost.DEFAULT_STAGE_WIDTH_DP)
        val h = max(1f, if (heightDp.isFinite() && heightDp > 0f) heightDp else StageHost.DEFAULT_STAGE_HEIGHT_DP)
        val enc = DrawListEncoder()
        val colors = config.palette.colors
        when (config.scene) {
            ShowcaseScene.Primitives -> paintPrimitives(enc, w, h, colors, config)
            ShowcaseScene.Telemetry -> paintTelemetry(enc, w, h, colors, config)
            ShowcaseScene.ClipStack -> paintClipStack(enc, w, h, colors, config)
            ShowcaseScene.Parity96 -> paintParity(enc, w, h, colors, config)
        }
        return enc.finish()
    }

    private fun scaled(x: Float, y: Float, width: Float, height: Float, zoom: Float): Pair<Float, Float> {
        val cx = width * 0.5f
        val cy = height * 0.5f
        return (cx + (x - cx) * zoom) to (cy + (y - cy) * zoom)
    }

    private fun paintGrid(p: DrawListEncoder, width: Float, height: Float, color: Int) {
        val step = 32f
        var x = step
        while (x < width) {
            p.strokeLine(x, 6f, x, height - 6f, 1f, color)
            x += step
        }
        var y = step
        while (y < height) {
            p.strokeLine(6f, y, width - 6f, y, 1f, color)
            y += step
        }
    }

    private fun paintSteppedGradientBar(
        p: DrawListEncoder,
        x: Float,
        y: Float,
        width: Float,
        height: Float,
        start: Rgb,
        end: Rgb,
        steps: Int = 12,
    ) {
        if (steps <= 0 || width <= 0f || height <= 0f) return
        val bandW = width / steps
        for (i in 0 until steps) {
            val t = if (steps == 1) 0f else i.toFloat() / (steps - 1)
            val r = (start.r + (end.r - start.r) * t).roundToInt()
            val g = (start.g + (end.g - start.g) * t).roundToInt()
            val b = (start.b + (end.b - start.b) * t).roundToInt()
            p.fillRect(x + i * bandW, y, bandW + 0.5f, height, packRgba(r, g, b))
        }
    }

    private fun paintPrimitives(
        p: DrawListEncoder,
        width: Float,
        height: Float,
        colors: PaletteColors,
        config: ShowcaseConfig,
    ) {
        val zoom = config.zoom.scale
        val wash = colors.wash(config.clampedWashOpacity)
        val shift = (config.phaseStep % 8) * 6f

        p.clear(colors.backdrop)
        paintGrid(p, width, height, colors.grid)

        if (config.clipEnabled) {
            val insetX = width * 0.14f
            val insetY = height * 0.14f
            p.clipRect(insetX, insetY, max(1f, width - insetX * 2f), max(1f, height - insetY * 2f))
        }

        val (rx, ry) = scaled(18f, 18f, width, height, zoom)
        p.fillRect(rx, ry, 92f * zoom, 62f * zoom, colors.surface)
        paintSteppedGradientBar(
            p,
            rx + 8f * zoom,
            ry + 8f * zoom,
            76f * zoom,
            14f * zoom,
            colors.gradientStart,
            colors.gradientEnd,
        )
        p.fillRect(rx + 14f * zoom, ry + 28f * zoom, 82f * zoom, 26f * zoom, wash)

        val (cardX, cardY) = scaled(124f, 18f, width, height, zoom)
        p.fillRoundedRect(cardX, cardY, 114f * zoom, 74f * zoom, 10f * zoom, colors.secondary)
        p.fillRoundedRect(
            cardX + 10f * zoom,
            cardY + 12f * zoom,
            (54f + shift * 0.5f) * zoom,
            16f * zoom,
            6f * zoom,
            colors.accent,
        )

        // Rotated diamond polygon demonstrating affine transform on polyline coordinates.
        val angle = config.phaseStep * 0.35
        val cosA = cos(angle).toFloat()
        val sinA = sin(angle).toFloat()
        val polyCx = cardX + 86f * zoom
        val polyCy = cardY + 46f * zoom
        val basePoly = listOf(0f to -16f, 16f to 0f, 0f to 16f, -16f to 0f, 0f to -16f)
        val transformed = basePoly.map { (lx, ly) ->
            (polyCx + (lx * zoom) * cosA - (ly * zoom) * sinA) to
                (polyCy + (lx * zoom) * sinA + (ly * zoom) * cosA)
        }
        p.strokePolyline(transformed, 2.2f * zoom, colors.accent)

        val (cx, cy) = scaled(274f, 60f, width, height, zoom)
        p.fillCircle(cx, cy, (28f + (config.phaseStep % 4) * 2.5f) * zoom, wash)
        p.fillCircle(cx, cy, 18f * zoom, colors.primary)
        p.fillCircle(cx + 8f * zoom, cy - 6f * zoom, 6f * zoom, colors.accent)

        val wave = ArrayList<Pair<Float, Float>>(8)
        for (idx in 0 until 8) {
            val phase = idx * 0.85 + config.phaseStep * 0.65
            val bx = 22f + idx * 39f
            val by = 142f + (sin(phase) * 24.0).toFloat()
            wave.add(scaled(bx, by, width, height, zoom))
        }
        p.strokePolyline(wave, 2.6f * zoom, colors.primary)
        for (pt in wave) {
            p.strokePolyline(listOf(pt), 6f * zoom, colors.accent)
        }

        val (lx0, ly0) = scaled(20f, 182f, width, height, zoom)
        val (lx1, ly1) = scaled(width - 20f, 182f, width, height, zoom)
        p.strokeLine(lx0, ly0, lx1, ly1, 2f * zoom, colors.secondary)

        if (config.clipEnabled) {
            p.restoreClip()
            p.fillRect(8f, 8f, 14f, 14f, colors.accent)
        }
    }

    private fun paintTelemetry(
        p: DrawListEncoder,
        width: Float,
        height: Float,
        colors: PaletteColors,
        config: ShowcaseConfig,
    ) {
        val zoom = config.zoom.scale
        val samples = List(24) { i ->
            val t = (i + config.phaseStep) * 0.45
            (50.0 + sin(t) * 28.0 * zoom + cos(t * 0.37) * 14.0).toFloat()
        }
        paintSparkline(p, samples, width, height, colors.primary, colors.backdrop, colors.wash(config.clampedWashOpacity))

        if (config.clipEnabled) {
            val clipY = min(20f, height * 0.2f)
            p.clipRect(width * 0.2f, clipY, max(1f, width * 0.6f), max(1f, height - clipY * 2f))
        }
        for (band in 0 until 4) {
            val bx = 36f + band * 76f + (config.phaseStep % 5) * 6f
            val by = 36f + band * 32f
            p.fillCircle(bx, by, 6f * zoom, colors.accent)
        }
        if (config.clipEnabled) {
            p.restoreClip()
        }
    }

    private fun paintSparkline(
        p: DrawListEncoder,
        samples: List<Float>,
        width: Float,
        height: Float,
        strokeColor: Int,
        backgroundColor: Int,
        peakBarColor: Int,
    ) {
        val padX = (width * 0.04f).coerceIn(4f, 12f)
        val padY = (height * 0.14f).coerceIn(4f, 12f)
        val plotW = max(1f, width - padX * 2f)
        val plotH = max(1f, height - padY * 2f)
        val gridColor = packRgba(148, 163, 184, 52)
        val baselineColor = packRgba(148, 163, 184, 90)

        p.clear(packRgba(0, 0, 0, 0))
        p.fillRoundedRect(0f, 0f, width, height, min(8f, height * 0.25f), backgroundColor)
        p.clipRect(1f, 1f, max(1f, width - 2f), max(1f, height - 2f))

        val midY = padY + plotH * 0.5f
        p.strokeLine(padX, padY, padX + plotW, padY, 1f, gridColor)
        p.strokeLine(padX, midY, padX + plotW, midY, 1f, gridColor)
        p.strokeLine(padX, padY + plotH, padX + plotW, padY + plotH, 1f, baselineColor)

        val finite = samples.filter { it.isFinite() }
        if (finite.size < 2) {
            p.restoreClip()
            return
        }
        var minV = finite.first()
        var maxV = finite.first()
        for (v in finite) {
            if (v < minV) minV = v
            if (v > maxV) maxV = v
        }
        val span = maxV - minV
        val denom = (finite.size - 1).toFloat()
        val points = List(finite.size) { i ->
            val t = i / denom
            val norm = if (abs(span) <= 1e-6f) 0.5f else ((finite[i] - minV) / span).coerceIn(0f, 1f)
            (padX + t * plotW) to (padY + (1f - norm) * plotH)
        }
        val last = points.last()
        val barW = (plotW / finite.size).coerceIn(3f, 10f)
        val barH = max(2f, padY + plotH - last.second)
        p.fillRect(max(padX, last.first - barW * 0.5f), last.second, barW, barH, peakBarColor)
        p.strokePolyline(points, 2f, strokeColor)
        p.fillCircle(last.first, last.second, 3.5f, strokeColor)
        p.restoreClip()
    }

    private fun paintClipStack(
        p: DrawListEncoder,
        width: Float,
        height: Float,
        colors: PaletteColors,
        config: ShowcaseConfig,
    ) {
        val zoom = config.zoom.scale
        val offset = (config.phaseStep % 6) * 8f
        val wash = colors.wash(config.clampedWashOpacity)

        p.clear(colors.backdrop)

        val pad1 = (20f / zoom).coerceIn(10f, 48f)
        p.clipRect(pad1, pad1, max(1f, width - pad1 * 2f), max(1f, height - pad1 * 2f))
        p.fillRect(0f, 0f, width, height, colors.surface)
        for (i in 0 until 12) {
            val x = -30f + i * 38f + offset
            p.strokeLine(x, 0f, x + 90f, height, 2f, colors.grid)
        }

        val extra = if (config.clipEnabled) 32f else 18f
        val pad2 = pad1 + extra
        p.clipRect(pad2, pad2, max(1f, width - pad2 * 2f), max(1f, height - pad2 * 2f))
        p.fillRoundedRect(0f, 0f, width, height, 16f, wash)
        p.fillCircle(width * 0.5f, height * 0.5f, 64f * zoom, colors.primary)
        p.fillCircle(width * 0.5f + (offset - 16f), height * 0.5f, 32f * zoom, colors.secondary)
        p.restoreClip()

        p.fillRoundedRect(pad1 + 8f, pad1 + 8f, 42f, 18f, 5f, colors.accent)
        p.restoreClip()

        p.fillRect(4f, 4f, 12f, 12f, colors.primary)
        p.fillRect(width - 16f, height - 16f, 12f, 12f, colors.accent)
    }

    private fun paintParity(
        p: DrawListEncoder,
        width: Float,
        height: Float,
        colors: PaletteColors,
        config: ShowcaseConfig,
    ) {
        emitCanonicalParity96x96(p)
        val x0 = 108f
        val panelW = max(1f, width - x0 - 12f)
        val panelH = max(1f, height - 24f)
        if (config.clipEnabled) {
            p.clipRect(x0, 12f, panelW, panelH)
        }
        p.fillRoundedRect(x0, 12f, panelW, panelH, 10f, colors.surface)
        val barCount = 6
        val zoom = config.zoom.scale
        val slotW = max(1f, panelW - 24f) / barCount
        val maxBarH = max(1f, height - 48f)
        val minBarH = min(14f, maxBarH)
        for (i in 0 until barCount) {
            val bx = x0 + 12f + i * slotW
            val phaseH = 26f + ((i + config.phaseStep) % 6) * 20f
            val bh = (phaseH * zoom).coerceIn(minBarH, maxBarH)
            val by = height - 22f - bh
            val col = if (i % 2 == 0) colors.primary else colors.secondary
            p.fillRoundedRect(bx, by, max(1f, slotW - 6f), bh, 4f, col)
        }
        if (config.clipEnabled) {
            p.restoreClip()
        }
    }

    /** Exact 12-op canonical 96x96 cross-host parity draw list (`nativeview_canvas::parity`). */
    private fun emitCanonicalParity96x96(p: DrawListEncoder) {
        p.clear(packRgba(10, 20, 30))
        p.fillRect(4f, 4f, 24f, 24f, packRgba(220, 38, 38))
        p.fillRoundedRect(34f, 4f, 24f, 24f, 6f, packRgba(16, 185, 129))
        p.fillCircle(76f, 16f, 10f, packRgba(37, 99, 235))
        p.fillRect(4f, 30f, 24f, 8f, packRgba(255, 255, 255, 128))
        p.strokeLine(4f, 42f, 92f, 42f, 4f, packRgba(245, 158, 11))
        p.strokePolyline(listOf(6f to 62f, 48f to 52f, 90f to 62f), 4f, packRgba(236, 72, 153))
        p.strokePolyline(listOf(84f to 80f), 6f, packRgba(251, 146, 60))
        p.clipRect(10f, 70f, 30f, 20f)
        p.fillRect(0f, 70f, 70f, 20f, packRgba(255, 255, 255))
        p.restoreClip()
        p.fillRect(52f, 74f, 16f, 12f, packRgba(56, 189, 248))
    }
}
