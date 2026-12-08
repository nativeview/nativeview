package io.github.nativeview.svg.example

import io.github.nativeview.host.Xxh64
import io.github.nativeview.modules.svg.SvgPicture
import io.github.nativeview.modules.svg.generated.NvSvgPicture
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.sin

/** Encoded canonical `nv.res.svg_picture` bytes plus summary metrics. */
data class EncodedPicture(
    val bytes: ByteArray,
    val metrics: PictureMetrics,
)

/** Flat little-endian `u32`-word `nv.res.svg_picture` encoder using single-source [NvSvgPicture] constants. */
class PictureEncoder(
    viewBoxX: Float,
    viewBoxY: Float,
    viewBoxWidth: Float,
    viewBoxHeight: Float,
) {
    private val out = ByteArrayOutputStream(512)
    private val scratch = ByteArray(4)
    private var opCount = 0
    private var shapeCount = 0
    private var hasCurrentColor = false

    init {
        u32(0) // opCount placeholder
        u32(0) // contentHashLo placeholder
        u32(0) // contentHashHi placeholder
        f32(viewBoxX)
        f32(viewBoxY)
        f32(max(1e-3f, viewBoxWidth))
        f32(max(1e-3f, viewBoxHeight))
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

    fun moveTo(x: Float, y: Float) {
        u32(NvSvgPicture.OP_MOVE_TO)
        f32(x)
        f32(y)
        opCount++
    }

    fun lineTo(x: Float, y: Float) {
        u32(NvSvgPicture.OP_LINE_TO)
        f32(x)
        f32(y)
        opCount++
    }

    fun quadTo(cx: Float, cy: Float, x: Float, y: Float) {
        u32(NvSvgPicture.OP_QUAD_TO)
        f32(cx)
        f32(cy)
        f32(x)
        f32(y)
        opCount++
    }

    fun cubicTo(c1x: Float, c1y: Float, c2x: Float, c2y: Float, x: Float, y: Float) {
        u32(NvSvgPicture.OP_CUBIC_TO)
        f32(c1x)
        f32(c1y)
        f32(c2x)
        f32(c2y)
        f32(x)
        f32(y)
        opCount++
    }

    fun close() {
        u32(NvSvgPicture.OP_CLOSE)
        opCount++
    }

    fun paintPath(flags: Int, fillRgba: Int = 0, strokeRgba: Int = 0, strokeWidth: Float = 0f) {
        val masked = flags and NvSvgPicture.ALL_PAINT_FLAGS
        if ((masked and SvgPicture.PAINT_CURRENT_COLOR_MASK) != 0) {
            hasCurrentColor = true
        }
        val cleanFill = if ((masked and SvgPicture.PAINT_FILL) != 0) fillRgba else 0
        val cleanStroke = if ((masked and SvgPicture.PAINT_STROKE) != 0) strokeRgba else 0
        u32(NvSvgPicture.OP_PAINT_PATH)
        u32(masked)
        u32(cleanFill)
        u32(cleanStroke)
        f32(max(0f, strokeWidth))
        opCount++
        shapeCount++
    }

    fun addRect(x: Float, y: Float, w: Float, h: Float) {
        moveTo(x, y)
        lineTo(x + w, y)
        lineTo(x + w, y + h)
        lineTo(x, y + h)
        close()
    }

    fun addPolygon(points: List<Pair<Float, Float>>) {
        if (points.isEmpty()) return
        moveTo(points.first().first, points.first().second)
        for (i in 1 until points.size) {
            lineTo(points[i].first, points[i].second)
        }
        close()
    }

    /** Appends a 4-cubic Bezier circle subpath (k = 0.55228475). */
    fun addCircle(cx: Float, cy: Float, r: Float) {
        val k = 0.55228475f * r
        moveTo(cx + r, cy)
        cubicTo(cx + r, cy + k, cx + k, cy + r, cx, cy + r)
        cubicTo(cx - k, cy + r, cx - r, cy + k, cx - r, cy)
        cubicTo(cx - r, cy - k, cx - k, cy - r, cx, cy - r)
        cubicTo(cx + k, cy - r, cx + r, cy - k, cx + r, cy)
        close()
    }

    fun addStar(cx: Float, cy: Float, outerR: Float, innerR: Float, points: Int) {
        val pts = ArrayList<Pair<Float, Float>>(points * 2)
        val step = PI / points
        for (i in 0 until points * 2) {
            val r = if (i % 2 == 0) outerR else innerR
            val angle = -PI * 0.5 + i * step
            pts.add((cx + (r * cos(angle)).toFloat()) to (cy + (r * sin(angle)).toFloat()))
        }
        addPolygon(pts)
    }

    fun finish(): EncodedPicture {
        val bytes = out.toByteArray()
        val bb = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
        bb.putInt(0, opCount)
        val contentHash = Xxh64.hash(bytes, 12, bytes.size - 12, 0L)
        bb.putInt(4, contentHash.toInt())
        bb.putInt(8, (contentHash ushr 32).toInt())

        val err = NvSvgPicture.validate(bytes)
        check(err == null) { "Encoded svg picture failed validation: $err" }
        return EncodedPicture(
            bytes = bytes,
            metrics = PictureMetrics(
                shapeCount = shapeCount,
                opCount = opCount,
                byteCount = bytes.size,
                hasCurrentColor = hasCurrentColor,
            ),
        )
    }
}

/** Encodes all 4 interactive SVG showcase scenes matching the cross-platform `nv.svg` showcase. */
object ShowcasePictures {
    private const val BASE_VIEWBOX_W = 320f
    private const val BASE_VIEWBOX_H = 140f

    fun encode(config: ShowcaseConfig): EncodedPicture {
        val scale = config.zoom.scale.coerceIn(0.5f, 2.0f)
        val vw = BASE_VIEWBOX_W / scale
        val vh = BASE_VIEWBOX_H / scale
        val vx = (BASE_VIEWBOX_W - vw) * 0.5f
        val vy = (BASE_VIEWBOX_H - vh) * 0.5f

        val enc = PictureEncoder(vx, vy, vw, vh)
        when (config.scene) {
            ShowcaseScene.IconsTint -> emitIconsTint(enc)
            ShowcaseScene.BezierFillRules -> emitBezierFillRules(enc)
            ShowcaseScene.TransformsClip -> emitTransformsClip(enc)
            ShowcaseScene.RtlMirroring -> emitRtlMirroring(enc)
        }
        return enc.finish()
    }

    private fun emitIconsTint(p: PictureEncoder) {
        val fixedGold = packRgba(250, 204, 21)
        val fixedCoral = packRgba(244, 63, 94)
        val fixedSlate = packRgba(148, 163, 184)
        val darkStroke = packRgba(15, 23, 42)
        val ccFull = packRgba(0, 0, 0, 255)
        val ccWash = packRgba(0, 0, 0, 110)
        val ccMid = packRgba(0, 0, 0, 185)

        // Shield badge with translucent currentColor fill and solid currentColor stroke + checkmark + gold star.
        p.moveTo(56f, 20f)
        p.lineTo(92f, 32f)
        p.lineTo(92f, 66f)
        p.cubicTo(92f, 94f, 74f, 110f, 56f, 118f)
        p.cubicTo(38f, 110f, 20f, 94f, 20f, 66f)
        p.lineTo(20f, 32f)
        p.close()
        p.paintPath(
            flags = SvgPicture.PAINT_FILL or SvgPicture.PAINT_FILL_CURRENT_COLOR or
                SvgPicture.PAINT_STROKE or SvgPicture.PAINT_STROKE_CURRENT_COLOR,
            fillRgba = ccWash,
            strokeRgba = ccFull,
            strokeWidth = 3f,
        )
        p.moveTo(38f, 66f)
        p.lineTo(51f, 80f)
        p.lineTo(76f, 50f)
        p.paintPath(
            flags = SvgPicture.PAINT_STROKE or SvgPicture.PAINT_STROKE_CURRENT_COLOR,
            strokeRgba = ccFull,
            strokeWidth = 5.5f,
        )
        p.addStar(86f, 26f, 11f, 4.8f, 5)
        p.paintPath(flags = SvgPicture.PAINT_FILL, fillRgba = fixedGold)

        // Notification bell using currentColor fill with fixed coral notification dot.
        val k = 0.55228475f * 26f
        p.moveTo(160f, 24f)
        p.cubicTo(160f + k, 24f, 186f, 50f - k, 186f, 50f)
        p.lineTo(186f, 78f)
        p.lineTo(196f, 92f)
        p.lineTo(124f, 92f)
        p.lineTo(134f, 78f)
        p.lineTo(134f, 50f)
        p.cubicTo(134f, 50f - k, 160f - k, 24f, 160f, 24f)
        p.close()
        p.paintPath(
            flags = SvgPicture.PAINT_FILL or SvgPicture.PAINT_FILL_CURRENT_COLOR or
                SvgPicture.PAINT_STROKE or SvgPicture.PAINT_STROKE_CURRENT_COLOR,
            fillRgba = ccFull,
            strokeRgba = ccMid,
            strokeWidth = 2f,
        )
        p.moveTo(148f, 98f)
        p.cubicTo(148f, 108f, 172f, 108f, 172f, 98f)
        p.close()
        p.paintPath(flags = SvgPicture.PAINT_FILL or SvgPicture.PAINT_FILL_CURRENT_COLOR, fillRgba = ccMid)
        p.addCircle(186f, 34f, 9f)
        p.paintPath(flags = SvgPicture.PAINT_FILL, fillRgba = fixedCoral)

        // Equalizer tracks mixing fixed and currentColor knobs.
        val tracks = listOf(38f to 244f, 70f to 276f, 102f to 256f)
        for ((idx, track) in tracks.withIndex()) {
            val (y, knobX) = track
            p.moveTo(224f, y)
            p.lineTo(298f, y)
            p.paintPath(flags = SvgPicture.PAINT_STROKE, strokeRgba = fixedSlate, strokeWidth = 4f)
            p.addCircle(knobX, y, 8.5f)
            if (idx == 1) {
                p.paintPath(
                    flags = SvgPicture.PAINT_FILL or SvgPicture.PAINT_STROKE,
                    fillRgba = fixedGold,
                    strokeRgba = darkStroke,
                    strokeWidth = 2f,
                )
            } else {
                p.paintPath(
                    flags = SvgPicture.PAINT_FILL or SvgPicture.PAINT_FILL_CURRENT_COLOR or SvgPicture.PAINT_STROKE,
                    fillRgba = ccFull,
                    strokeRgba = darkStroke,
                    strokeWidth = 2f,
                )
            }
        }
    }

    private fun emitBezierFillRules(p: PictureEncoder) {
        val fixedAmber = packRgba(251, 191, 36)
        val fixedRose = packRgba(244, 63, 94)
        val fixedIndigo = packRgba(129, 140, 248)
        val ccFull = packRgba(0, 0, 0, 255)
        val ccMid = packRgba(0, 0, 0, 175)

        // EvenOdd hollow ring vs NonZero solid concentric circles + star.
        p.addCircle(58f, 70f, 38f)
        p.addCircle(58f, 70f, 19f)
        p.paintPath(
            flags = SvgPicture.PAINT_FILL or SvgPicture.PAINT_FILL_CURRENT_COLOR or
                SvgPicture.PAINT_EVEN_ODD or SvgPicture.PAINT_STROKE,
            fillRgba = ccFull,
            strokeRgba = fixedAmber,
            strokeWidth = 2.5f,
        )
        p.addCircle(152f, 70f, 36f)
        p.addCircle(152f, 70f, 18f)
        p.paintPath(
            flags = SvgPicture.PAINT_FILL or SvgPicture.PAINT_FILL_CURRENT_COLOR or SvgPicture.PAINT_STROKE,
            fillRgba = ccMid,
            strokeRgba = fixedIndigo,
            strokeWidth = 2.5f,
        )
        p.addStar(152f, 70f, 24f, 10f, 6)
        p.paintPath(flags = SvgPicture.PAINT_FILL or SvgPicture.PAINT_EVEN_ODD, fillRgba = fixedAmber)

        // CubicTo, QuadTo, and jagged polyline exercising all stroke caps & joins.
        p.moveTo(212f, 42f)
        p.cubicTo(234f, 8f, 268f, 76f, 298f, 34f)
        p.paintPath(
            flags = SvgPicture.PAINT_STROKE or SvgPicture.PAINT_STROKE_CURRENT_COLOR,
            strokeRgba = ccFull,
            strokeWidth = 6f,
        )
        p.moveTo(212f, 72f)
        p.quadTo(255f, 34f, 298f, 72f)
        p.paintPath(
            flags = SvgPicture.PAINT_STROKE or SvgPicture.PAINT_STROKE_CAP_BUTT or SvgPicture.PAINT_STROKE_JOIN_MITER,
            strokeRgba = fixedRose,
            strokeWidth = 5.5f,
        )
        p.moveTo(214f, 114f)
        p.lineTo(238f, 92f)
        p.lineTo(260f, 116f)
        p.lineTo(286f, 92f)
        p.lineTo(302f, 110f)
        p.paintPath(
            flags = SvgPicture.PAINT_STROKE or SvgPicture.PAINT_STROKE_CAP_SQUARE or SvgPicture.PAINT_STROKE_JOIN_BEVEL,
            strokeRgba = fixedAmber,
            strokeWidth = 5f,
        )
    }

    private fun emitTransformsClip(p: PictureEncoder) {
        val fixedCyan = packRgba(34, 211, 238)
        val fixedViolet = packRgba(167, 139, 250)
        val maskBg = packRgba(15, 23, 42, 225)
        val darkStroke = packRgba(15, 23, 42)
        val ccFull = packRgba(0, 0, 0, 255)
        val ccLight = packRgba(0, 0, 0, 95)
        val ccSoft = packRgba(0, 0, 0, 165)

        for (idx in 0 until 7) {
            val offset = idx * 44f - 20f
            p.moveTo(offset, 130f)
            p.lineTo(offset + 110f, 10f)
            p.paintPath(
                flags = SvgPicture.PAINT_STROKE or SvgPicture.PAINT_STROKE_CURRENT_COLOR or SvgPicture.PAINT_STROKE_CAP_BUTT,
                strokeRgba = ccLight,
                strokeWidth = 3f,
            )
        }

        val cx = 160f
        val cy = 70f
        data class DiamondSpec(val angle: Double, val rx: Float, val ry: Float, val isCc: Boolean, val fill: Int)
        val diamonds = listOf(
            DiamondSpec(0.0, 58f, 22f, true, ccFull),
            DiamondSpec(PI * 0.25, 54f, 18f, false, fixedViolet),
            DiamondSpec(PI * 0.5, 58f, 22f, false, fixedCyan),
            DiamondSpec(PI * 0.75, 54f, 18f, true, ccSoft),
        )
        for (d in diamonds) {
            val s = sin(d.angle).toFloat()
            val c = cos(d.angle).toFloat()
            val raw = listOf(d.rx to 0f, 0f to d.ry, -d.rx to 0f, 0f to -d.ry)
            val rotated = raw.map { (px, py) -> (cx + px * c - py * s) to (cy + px * s + py * c) }
            p.addPolygon(rotated)
            p.paintPath(
                flags = SvgPicture.PAINT_FILL or
                    (if (d.isCc) SvgPicture.PAINT_FILL_CURRENT_COLOR else 0) or
                    SvgPicture.PAINT_STROKE or
                    SvgPicture.PAINT_STROKE_JOIN_MITER,
                fillRgba = d.fill,
                strokeRgba = darkStroke,
                strokeWidth = 1.5f,
            )
        }

        p.addRect(12f, 10f, 296f, 120f)
        p.addCircle(cx, cy, 52f)
        p.paintPath(
            flags = SvgPicture.PAINT_FILL or SvgPicture.PAINT_EVEN_ODD or
                SvgPicture.PAINT_STROKE or SvgPicture.PAINT_STROKE_CURRENT_COLOR,
            fillRgba = maskBg,
            strokeRgba = ccFull,
            strokeWidth = 2.5f,
        )
        p.addCircle(cx, cy, 10f)
        p.paintPath(flags = SvgPicture.PAINT_FILL, fillRgba = packRgba(250, 204, 21))
    }

    private fun emitRtlMirroring(p: PictureEncoder) {
        val fixedAmber = packRgba(250, 204, 21)
        val fixedSlate = packRgba(148, 163, 184, 110)
        val ccFull = packRgba(0, 0, 0, 255)
        val ccMid = packRgba(0, 0, 0, 185)

        p.addPolygon(
            listOf(
                22f to 44f,
                84f to 44f,
                84f to 22f,
                134f to 70f,
                84f to 118f,
                84f to 96f,
                22f to 96f,
            ),
        )
        p.paintPath(
            flags = SvgPicture.PAINT_FILL or SvgPicture.PAINT_FILL_CURRENT_COLOR or SvgPicture.PAINT_STROKE,
            fillRgba = ccFull,
            strokeRgba = fixedAmber,
            strokeWidth = 3f,
        )
        p.addRect(24f, 16f, 56f, 12f)
        p.paintPath(flags = SvgPicture.PAINT_FILL, fillRgba = fixedAmber)
        p.addRect(24f, 112f, 44f, 12f)
        p.paintPath(flags = SvgPicture.PAINT_FILL or SvgPicture.PAINT_FILL_CURRENT_COLOR, fillRgba = ccMid)
        p.addCircle(284f, 70f, 7f)
        p.paintPath(flags = SvgPicture.PAINT_STROKE, strokeRgba = fixedSlate, strokeWidth = 2f)
    }
}
