package io.github.nativeview.mediafit.example

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.view.View
import io.github.nativeview.mediafit.MediaFitPlacement
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * Custom zero-AndroidX Android [View] stage that generates a deterministic quadrant-colored
 * calibration [Bitmap] at the active decoded dimensions and paints the exact source crop into
 * the destination rectangle computed by `MediaFitPlacement`.
 *
 * All [Paint], [Rect], [RectF], and [Bitmap] instances are reused across frames so [onDraw]
 * performs zero heap allocations.
 */
class MediaFitStageView(context: Context) : View(context) {
    private val backdropPaint = Paint().apply {
        style = Paint.Style.FILL
        color = STAGE_WELL_BG
    }
    private val checkerPaint = Paint().apply {
        style = Paint.Style.FILL
        color = STAGE_CHECKER_ALT
    }
    private val bitmapPaint = Paint().apply {
        isAntiAlias = false
        isDither = false
        isFilterBitmap = true
    }
    private val frameBorderPaint = Paint().apply {
        style = Paint.Style.STROKE
        strokeWidth = 2f
        color = STAGE_BORDER
    }

    private val srcRect = Rect()
    private val dstRect = RectF()
    private val tileRect = RectF()
    private val borderRect = RectF()

    private var patternBitmap: Bitmap? = null
    private var patternWidth: Int = 0
    private var patternHeight: Int = 0

    var evaluation: FitEvaluation = ShowcaseState().evaluate()
        private set

    var isDisposed: Boolean = false
        private set

    val isFilterBitmapEnabled: Boolean
        get() = bitmapPaint.isFilterBitmap

    internal fun ownedBitmapForTest(): Bitmap? = patternBitmap

    private fun safeDensity(): Float =
        resources.displayMetrics.density.takeIf { it.isFinite() && it > 0f } ?: 1f

    private fun dp(value: Float): Int =
        (value * safeDensity()).roundToInt().coerceAtLeast(1)

    fun applyEvaluation(next: FitEvaluation) {
        if (isDisposed) return
        val prevContainer = evaluation.state.container
        val nextContainer = next.state.container
        val containerChanged =
            prevContainer.width != nextContainer.width || prevContainer.height != nextContainer.height
        evaluation = next
        ensureCalibrationBitmap(next.decodedWidth, next.decodedHeight)
        applySamplingToBitmap(next)
        if (containerChanged) {
            requestLayout()
        }
        invalidate()
    }

    fun dispose() {
        isDisposed = true
        releaseCalibrationBitmap()
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        if (!isDisposed) {
            ensureCalibrationBitmap(evaluation.decodedWidth, evaluation.decodedHeight)
            applySamplingToBitmap(evaluation)
        }
    }

    override fun onDetachedFromWindow() {
        releaseCalibrationBitmap()
        super.onDetachedFromWindow()
    }

    private fun releaseCalibrationBitmap() {
        val bmp = patternBitmap
        patternBitmap = null
        patternWidth = 0
        patternHeight = 0
        if (bmp != null && !bmp.isRecycled) {
            bmp.recycle()
        }
    }

    /**
     * Synchronizes Android's [Paint.isFilterBitmap] and [Bitmap.setHasMipMap] flags with the
     * resolved sampling mode. Android's [Canvas.drawBitmap] does not expose a native bicubic
     * filter, so [MediaFitPlacement.ResolvedSampling.CUBIC] intentionally maps to bilinear
     * filtering (`isFilterBitmap = true`, `hasMipMap = false`).
     */
    private fun applySamplingToBitmap(eval: FitEvaluation) {
        bitmapPaint.isFilterBitmap = eval.filterBitmap
        val bmp = patternBitmap
        if (bmp != null && !bmp.isRecycled) {
            bmp.setHasMipMap(eval.resolvedSampling == MediaFitPlacement.ResolvedSampling.TRILINEAR)
        }
    }

    private fun ensureCalibrationBitmap(targetW: Int, targetH: Int) {
        val w = targetW.coerceAtLeast(1)
        val h = targetH.coerceAtLeast(1)
        val existing = patternBitmap
        if (existing != null && !existing.isRecycled && patternWidth == w && patternHeight == h) {
            return
        }
        val next = createCalibrationBitmap(w, h)
        patternBitmap = next
        patternWidth = w
        patternHeight = h
        if (existing != null && !existing.isRecycled) {
            existing.recycle()
        }
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val desiredW = dp(evaluation.state.container.width.toFloat())
        val desiredH = dp(evaluation.state.container.height.toFloat())

        val widthMode = MeasureSpec.getMode(widthMeasureSpec)
        val widthSize = MeasureSpec.getSize(widthMeasureSpec).coerceAtLeast(0)
        val heightMode = MeasureSpec.getMode(heightMeasureSpec)
        val heightSize = MeasureSpec.getSize(heightMeasureSpec).coerceAtLeast(0)

        val measuredW: Int
        val measuredH: Int
        when {
            widthMode == MeasureSpec.EXACTLY && heightMode == MeasureSpec.EXACTLY -> {
                measuredW = widthSize
                measuredH = heightSize
            }
            widthMode == MeasureSpec.EXACTLY -> {
                val maxH = if (heightMode == MeasureSpec.UNSPECIFIED) Int.MAX_VALUE else heightSize
                measuredW = widthSize
                measuredH = if (widthSize == 0 || maxH == 0) {
                    0
                } else {
                    (widthSize.toFloat() * desiredH.toFloat() / desiredW.toFloat())
                        .roundToInt()
                        .coerceIn(1, maxH)
                }
            }
            heightMode == MeasureSpec.EXACTLY -> {
                val maxW = if (widthMode == MeasureSpec.UNSPECIFIED) Int.MAX_VALUE else widthSize
                measuredH = heightSize
                measuredW = if (heightSize == 0 || maxW == 0) {
                    0
                } else {
                    (heightSize.toFloat() * desiredW.toFloat() / desiredH.toFloat())
                        .roundToInt()
                        .coerceIn(1, maxW)
                }
            }
            else -> {
                val maxW = if (widthMode == MeasureSpec.UNSPECIFIED) Int.MAX_VALUE else widthSize
                val maxH = if (heightMode == MeasureSpec.UNSPECIFIED) Int.MAX_VALUE else heightSize
                if (maxW == 0 || maxH == 0) {
                    measuredW = 0
                    measuredH = 0
                } else {
                    var scale = 1f
                    if (widthMode == MeasureSpec.AT_MOST && desiredW > maxW) {
                        scale = min(scale, maxW.toFloat() / desiredW.toFloat())
                    }
                    if (heightMode == MeasureSpec.AT_MOST && desiredH > maxH) {
                        scale = min(scale, maxH.toFloat() / desiredH.toFloat())
                    }
                    measuredW = (desiredW * scale).roundToInt().coerceIn(1, maxW)
                    measuredH = (desiredH * scale).roundToInt().coerceIn(1, maxH)
                }
            }
        }
        setMeasuredDimension(measuredW, measuredH)
    }

    override fun onDraw(canvas: Canvas) {
        if (isDisposed) return
        val w = width.toFloat()
        val h = height.toFloat()
        if (w <= 0f || h <= 0f) return

        canvas.drawRect(0f, 0f, w, h, backdropPaint)

        val tile = CHECKER_TILE_PX
        var row = 0
        var y = 0f
        while (y < h) {
            var col = 0
            var x = 0f
            while (x < w) {
                if (((row + col) and 1) == 1) {
                    tileRect.set(x, y, (x + tile).coerceAtMost(w), (y + tile).coerceAtMost(h))
                    canvas.drawRect(tileRect, checkerPaint)
                }
                x += tile
                col++
            }
            y += tile
            row++
        }

        val bmp = patternBitmap
        val placement = evaluation.placement
        if (bmp != null && !bmp.isRecycled && placement != null && placement.srcW > 0f && placement.srcH > 0f) {
            val containerW = evaluation.state.container.width.coerceAtLeast(1).toFloat()
            val containerH = evaluation.state.container.height.coerceAtLeast(1).toFloat()
            val sx = w / containerW
            val sy = h / containerH

            val srcLeft = placement.srcX.roundToInt().coerceIn(0, bmp.width - 1)
            val srcTop = placement.srcY.roundToInt().coerceIn(0, bmp.height - 1)
            val srcRight = (placement.srcX + placement.srcW).roundToInt().coerceIn(srcLeft + 1, bmp.width)
            val srcBottom = (placement.srcY + placement.srcH).roundToInt().coerceIn(srcTop + 1, bmp.height)
            srcRect.set(srcLeft, srcTop, srcRight, srcBottom)

            dstRect.set(
                placement.dstX * sx,
                placement.dstY * sy,
                (placement.dstX + placement.dstW) * sx,
                (placement.dstY + placement.dstH) * sy,
            )

            bitmapPaint.isFilterBitmap = evaluation.filterBitmap
            val wantMipMap = evaluation.resolvedSampling == MediaFitPlacement.ResolvedSampling.TRILINEAR
            if (bmp.hasMipMap() != wantMipMap) {
                bmp.setHasMipMap(wantMipMap)
            }
            canvas.drawBitmap(bmp, srcRect, dstRect, bitmapPaint)
        }

        borderRect.set(1f, 1f, (w - 1f).coerceAtLeast(1f), (h - 1f).coerceAtLeast(1f))
        canvas.drawRect(borderRect, frameBorderPaint)
    }

    companion object {
        const val STAGE_WELL_BG: Int = 0xFF0F172A.toInt()
        const val STAGE_CHECKER_ALT: Int = 0xFF151F36.toInt()
        const val STAGE_BORDER: Int = 0xFF38BDF8.toInt()

        private const val CHECKER_TILE_PX = 16f

        private val QUAD_TL_BG = Color.rgb(136, 19, 55)
        private val QUAD_TR_BG = Color.rgb(12, 74, 110)
        private val QUAD_BL_BG = Color.rgb(6, 78, 59)
        private val QUAD_BR_BG = Color.rgb(120, 53, 15)

        private val MARKER_TL = Color.rgb(251, 113, 133)
        private val MARKER_TR = Color.rgb(56, 189, 248)
        private val MARKER_BL = Color.rgb(52, 211, 153)
        private val MARKER_BR = Color.rgb(251, 191, 36)

        private val GRID_LINE = Color.argb(64, 255, 255, 255)
        private val DIAG_LINE = Color.argb(88, 255, 255, 255)
        private val RING_OUTER = Color.rgb(248, 250, 252)
        private val RING_INNER = Color.rgb(56, 189, 248)
        private val SOURCE_BORDER = Color.argb(220, 248, 250, 252)

        /**
         * Renders a deterministic four-quadrant calibration pattern (matching the desktop/web
         * media-fit showcase palette) into a newly allocated [Bitmap].
         */
        fun createCalibrationBitmap(width: Int, height: Int): Bitmap {
            val w = width.coerceAtLeast(1)
            val h = height.coerceAtLeast(1)
            val bitmap = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
            val canvas = Canvas(bitmap)
            val fw = w.toFloat()
            val fh = h.toFloat()
            val halfW = fw * 0.5f
            val halfH = fh * 0.5f

            val fillPaint = Paint().apply { style = Paint.Style.FILL }
            fillPaint.color = QUAD_TL_BG
            canvas.drawRect(0f, 0f, halfW, halfH, fillPaint)
            fillPaint.color = QUAD_TR_BG
            canvas.drawRect(halfW, 0f, fw, halfH, fillPaint)
            fillPaint.color = QUAD_BL_BG
            canvas.drawRect(0f, halfH, halfW, fh, fillPaint)
            fillPaint.color = QUAD_BR_BG
            canvas.drawRect(halfW, halfH, fw, fh, fillPaint)

            val linePaint = Paint().apply {
                style = Paint.Style.STROKE
                isAntiAlias = true
                strokeWidth = 1f
                color = GRID_LINE
            }
            for (col in 1 until 8) {
                val x = fw * (col / 8f)
                canvas.drawLine(x, 0f, x, fh, linePaint)
            }
            for (row in 1 until 6) {
                val y = fh * (row / 6f)
                canvas.drawLine(0f, y, fw, y, linePaint)
            }

            linePaint.strokeWidth = 1.25f
            linePaint.color = DIAG_LINE
            canvas.drawLine(0f, 0f, fw, fh, linePaint)
            canvas.drawLine(fw, 0f, 0f, fh, linePaint)

            val minDim = min(fw, fh)
            val radius = minDim * 0.28f
            linePaint.strokeWidth = (minDim * 0.012f).coerceAtLeast(1.5f)
            linePaint.color = RING_OUTER
            canvas.drawCircle(halfW, halfH, radius, linePaint)
            linePaint.strokeWidth = (minDim * 0.009f).coerceAtLeast(1.25f)
            linePaint.color = RING_INNER
            canvas.drawCircle(halfW, halfH, radius * 0.45f, linePaint)

            val pad = (minDim * 0.16f).coerceAtLeast(8f)
            val inset = pad * 0.25f
            fillPaint.color = MARKER_TL
            canvas.drawRect(inset, inset, inset + pad, inset + pad, fillPaint)
            fillPaint.color = MARKER_TR
            canvas.drawRect(fw - pad - inset, inset, fw - inset, inset + pad, fillPaint)
            fillPaint.color = MARKER_BL
            canvas.drawRect(inset, fh - pad - inset, inset + pad, fh - inset, fillPaint)
            fillPaint.color = MARKER_BR
            canvas.drawRect(fw - pad - inset, fh - pad - inset, fw - inset, fh - inset, fillPaint)

            linePaint.strokeWidth = 1.5f
            linePaint.color = SOURCE_BORDER
            canvas.drawRect(0.75f, 0.75f, (fw - 0.75f).coerceAtLeast(0.75f), (fh - 0.75f).coerceAtLeast(0.75f), linePaint)

            return bitmap
        }
    }
}
