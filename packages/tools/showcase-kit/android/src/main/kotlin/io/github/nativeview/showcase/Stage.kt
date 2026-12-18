package io.github.nativeview.showcase

import android.app.Activity
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.FrameLayout

/**
 * The frame a showcase renders its scene into. A size change re-runs [onResize] once, after the
 * layout pass (never while the hosting activity is finishing or destroyed); [widthDp] / [heightDp]
 * report the laid-out size, or the defaults before the first layout.
 */
class StageFrame(
    context: Context,
    private val defaultWidthDp: Float,
    private val defaultHeightDp: Float,
    onResize: () -> Unit,
) : FrameLayout(context) {
    private val density = safeDensity(context)
    private val pendingResize = Runnable {
        val activity = context as? Activity
        if (activity == null || (!activity.isDestroyed && !activity.isFinishing)) onResize()
    }

    init {
        addOnLayoutChangeListener { _, l, t, r, b, ol, ot, or, ob ->
            if (r - l != or - ol || b - t != ob - ot) {
                removeCallbacks(pendingResize)
                post(pendingResize)
            }
        }
    }

    val widthDp: Float get() = if (width > 0) width / density else defaultWidthDp

    val heightDp: Float get() = if (height > 0) height / density else defaultHeightDp

    override fun onDetachedFromWindow() {
        removeCallbacks(pendingResize)
        super.onDetachedFromWindow()
    }
}

/**
 * Draws [view] at [widthPx] x [heightPx] into a software ARGB_8888 [Bitmap] for verification, then
 * restores its previous measure and layout.
 */
fun snapshotView(view: View, widthPx: Int, heightPx: Int): Bitmap {
    val w = widthPx.coerceAtLeast(1)
    val h = heightPx.coerceAtLeast(1)
    val prevLeft = view.left
    val prevTop = view.top
    val prevRight = view.right
    val prevBottom = view.bottom
    val prevMeasuredWidth = view.measuredWidth
    val prevMeasuredHeight = view.measuredHeight
    return try {
        view.measure(
            View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY),
        )
        view.layout(0, 0, w, h)
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        try {
            view.draw(Canvas(bmp))
        } catch (t: Throwable) {
            bmp.recycle()
            throw t
        }
        bmp
    } finally {
        view.measure(
            View.MeasureSpec.makeMeasureSpec(prevMeasuredWidth, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(prevMeasuredHeight, View.MeasureSpec.EXACTLY),
        )
        view.layout(prevLeft, prevTop, prevRight, prevBottom)
    }
}
