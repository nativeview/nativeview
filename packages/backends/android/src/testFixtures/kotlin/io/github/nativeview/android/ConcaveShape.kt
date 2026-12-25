package io.github.nativeview.android

import io.github.nativeview.host.BoxShapeNative

/** Test `nv.res.box_shape` backend: a box without its top-left 30 x 30 px corner. */
object ConcaveShape : BoxShapeNative.Backend {
    /** Any active (non-`None`) shape resource. */
    val BYTES = byteArrayOf(3, 0, 0, 0)

    override fun resolveBoxShape(
        shapeBytes: ByteArray, x: Float, y: Float, w: Float, h: Float, insetPx: Float,
        outVerbs: ByteArray?, outCoords: FloatArray?, outCounts: IntArray,
    ): Int {
        val l = x + insetPx
        val t = y + insetPx
        val r = x + w - insetPx
        val b = y + h - insetPx
        if (r <= l || b <= t) return BoxShapeNative.STATUS_INVALID
        outCounts[0] = 7
        outCounts[1] = 12
        if (outVerbs == null || outVerbs.size < 7 || outCoords == null || outCoords.size < 12) {
            return BoxShapeNative.STATUS_TRUNCATED
        }
        val cutX = x + 30f + insetPx
        val cutY = y + 30f + insetPx
        outVerbs[0] = BoxShapeNative.VERB_MOVE_TO
        for (i in 1..5) outVerbs[i] = BoxShapeNative.VERB_LINE_TO
        outVerbs[6] = BoxShapeNative.VERB_CLOSE
        floatArrayOf(cutX, t, r, t, r, b, l, b, l, cutY, cutX, cutY).copyInto(outCoords)
        return BoxShapeNative.STATUS_OK
    }

    override fun boxShapeContainsPoint(shapeBytes: ByteArray, px: Float, py: Float, w: Float, h: Float): Boolean =
        px in 0f..w && py in 0f..h && !(px < 30f && py < 30f)
}
