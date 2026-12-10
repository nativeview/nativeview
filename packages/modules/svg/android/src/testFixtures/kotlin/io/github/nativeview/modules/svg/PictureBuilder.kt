package io.github.nativeview.modules.svg

import io.github.nativeview.host.Xxh64
import io.github.nativeview.modules.svg.generated.NvSvgPicture
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Shared test encoder for `nv.res.svg_picture` streams covering paths, linear/radial gradients,
 * stroke dashes, clips, and isolated filter layers. Shared across Android Views and Jetpack
 * Compose unit tests via `testFixtures`.
 */
class PictureBuilder(
    private val vx: Float = 0f,
    private val vy: Float = 0f,
    private val vw: Float = 100f,
    private val vh: Float = 100f,
) {
    private val words = ArrayList<Int>(64)
    private var opCount = 0

    private fun f(v: Float): Int = java.lang.Float.floatToRawIntBits(v)

    fun moveTo(x: Float, y: Float) = apply {
        words.add(NvSvgPicture.OP_MOVE_TO)
        words.add(f(x))
        words.add(f(y))
        opCount++
    }

    fun lineTo(x: Float, y: Float) = apply {
        words.add(NvSvgPicture.OP_LINE_TO)
        words.add(f(x))
        words.add(f(y))
        opCount++
    }

    fun close() = apply {
        words.add(NvSvgPicture.OP_CLOSE)
        opCount++
    }

    fun rect(x: Float, y: Float, w: Float, h: Float) = apply {
        moveTo(x, y)
        lineTo(x + w, y)
        lineTo(x + w, y + h)
        lineTo(x, y + h)
        close()
    }

    fun beginLinearGradient(
        slot: Int,
        spread: Int,
        x1: Float,
        y1: Float,
        x2: Float,
        y2: Float,
        a: Float = 1f,
        b: Float = 0f,
        c: Float = 0f,
        d: Float = 1f,
        e: Float = 0f,
        fVal: Float = 0f,
    ) = apply {
        words.add(NvSvgPicture.OP_BEGIN_LINEAR_GRADIENT)
        words.add(slot)
        words.add(spread)
        words.add(f(x1))
        words.add(f(y1))
        words.add(f(x2))
        words.add(f(y2))
        words.add(f(a))
        words.add(f(b))
        words.add(f(c))
        words.add(f(d))
        words.add(f(e))
        words.add(f(fVal))
        opCount++
    }

    fun beginRadialGradient(
        slot: Int,
        spread: Int,
        cx: Float,
        cy: Float,
        r: Float,
        fx: Float = cx,
        fy: Float = cy,
        fr: Float = 0f,
        a: Float = 1f,
        b: Float = 0f,
        c: Float = 0f,
        d: Float = 1f,
        e: Float = 0f,
        fVal: Float = 0f,
    ) = apply {
        words.add(NvSvgPicture.OP_BEGIN_RADIAL_GRADIENT)
        words.add(slot)
        words.add(spread)
        words.add(f(cx))
        words.add(f(cy))
        words.add(f(r))
        words.add(f(fx))
        words.add(f(fy))
        words.add(f(fr))
        words.add(f(a))
        words.add(f(b))
        words.add(f(c))
        words.add(f(d))
        words.add(f(e))
        words.add(f(fVal))
        opCount++
    }

    fun stop(offset: Float, rgba: Int) = apply {
        words.add(NvSvgPicture.OP_GRADIENT_STOP)
        words.add(f(offset))
        words.add(rgba)
        opCount++
    }

    fun dashPair(on: Float, off: Float) = apply {
        words.add(NvSvgPicture.OP_STROKE_DASH_PAIR)
        words.add(f(on))
        words.add(f(off))
        opCount++
    }

    fun dashOffset(offset: Float) = apply {
        words.add(NvSvgPicture.OP_STROKE_DASH_OFFSET)
        words.add(f(offset))
        opCount++
    }

    fun paintPath(flags: Int, fillRgba: Int = 0, strokeRgba: Int = 0, strokeWidth: Float = 0f) = apply {
        words.add(NvSvgPicture.OP_PAINT_PATH)
        words.add(flags)
        words.add(fillRgba)
        words.add(strokeRgba)
        words.add(f(strokeWidth))
        opCount++
    }

    fun pushClip(evenOdd: Boolean) = apply {
        words.add(NvSvgPicture.OP_PUSH_CLIP)
        words.add(if (evenOdd) 1 else 0)
        opCount++
    }

    fun popClip() = apply {
        words.add(NvSvgPicture.OP_POP_CLIP)
        opCount++
    }

    fun pushLayer(
        opacity: Float = 1f,
        blurSigma: Float = 0f,
        shadowDx: Float = 0f,
        shadowDy: Float = 0f,
        shadowSigma: Float = 0f,
        shadowRgba: Int = 0,
    ) = apply {
        words.add(NvSvgPicture.OP_PUSH_LAYER)
        words.add(f(opacity))
        words.add(f(blurSigma))
        words.add(f(shadowDx))
        words.add(f(shadowDy))
        words.add(f(shadowSigma))
        words.add(shadowRgba)
        opCount++
    }

    fun popLayer() = apply {
        words.add(NvSvgPicture.OP_POP_LAYER)
        opCount++
    }

    fun build(): ByteArray {
        val totalWords = 7 + words.size
        val buf = ByteBuffer.allocate(totalWords * 4).order(ByteOrder.LITTLE_ENDIAN)
        buf.putInt(0, opCount)
        buf.putFloat(12, vx)
        buf.putFloat(16, vy)
        buf.putFloat(20, vw)
        buf.putFloat(24, vh)
        for (i in words.indices) {
            buf.putInt(28 + i * 4, words[i])
        }
        val bytes = buf.array()
        val hash = Xxh64.hash(bytes, 12, bytes.size - 12, 0L)
        buf.putInt(4, hash.toInt())
        buf.putInt(8, (hash ushr 32).toInt())
        return bytes
    }

    companion object {
        @JvmStatic
        fun rgba(r: Int, g: Int, b: Int, a: Int = 255): Int =
            (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)
    }
}
