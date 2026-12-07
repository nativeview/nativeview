package io.github.nativeview.modules.svg

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import java.io.File

/**
 * Shared cross-host `nv.svg` fixture (`packages/modules/svg/tests/fixtures`): the canonical
 * `native_paint.svgpic` bytes, the fixture tint, and the pixels every native renderer must produce.
 */
object SvgFixture {
    private val dir: File = run {
        System.getProperty("nv.svg.fixtures")?.let { return@run File(it) }
        var cur: File? = File(".").canonicalFile
        while (cur != null) {
            val candidate = File(cur, "packages/modules/svg/tests/fixtures")
            if (candidate.isDirectory) return@run candidate
            cur = cur.parentFile
        }
        File("../../../packages/modules/svg/tests/fixtures")
    }

    /** One expected pixel: straight ARGB untinted and under [tint] (`0`: untouched). */
    data class Pixel(val x: Int, val y: Int, val untinted: Int, val tinted: Int)

    val picture: ByteArray get() = File(dir, "native_paint.svgpic").readBytes()

    private val lines: List<String>
        get() = File(dir, "native_paint.expect").readLines().filter { it.isNotBlank() && !it.startsWith("#") }

    /** `RRGGBBAA` -> ARGB. */
    private fun argb(hex: String): Int = hex.toLong(16).toInt().let { (it ushr 8) or (it shl 24) }

    /** The fixture tint, packed like the `nv.svg` tint word (`r | g << 8 | b << 16 | a << 24`). */
    val tint: Int
        get() {
            val (key, hex) = lines.first().trim().split(" ")
            assertEquals("tint", key)
            val rgba = hex.toLong(16).toInt()
            return (rgba ushr 24) or (((rgba ushr 16) and 0xFF) shl 8) or (((rgba ushr 8) and 0xFF) shl 16) or (rgba shl 24)
        }

    val expectations: List<Pixel>
        get() = lines.drop(1).filterNot { it.startsWith("round ") }.map { line ->
            val f = line.trim().split(" ")
            assertEquals("x y UNTINTED TINTED: $line", 4, f.size)
            Pixel(f[0].toInt(), f[1].toInt(), argb(f[2]), argb(f[3]))
        }

    /** Shared `(tintA, paintA, wantA)` alpha-product rounding vectors from `native_paint.expect`. */
    val roundingVectors: List<IntArray>
        get() = lines.filter { it.startsWith("round ") }.map { line ->
            val f = line.trim().split(" ")
            assertEquals("round TINT_A PAINT_A WANT_A: $line", 4, f.size)
            intArrayOf(f[1].toInt(), f[2].toInt(), f[3].toInt())
        }

    /** Packs `(r, g, b, a)` like the `nv.svg` tint word. */
    fun packTint(r: Int, g: Int, b: Int, a: Int = 255): Int = r or (g shl 8) or (b shl 16) or (a shl 24)

    /**
     * Checks `pixel(x, y) -> argb` (straight) against every expectation shifted by [offsetX],
     * untinted or under [tint]. Tolerance ±3 per channel; untouched means alpha <= 3.
     */
    fun check(label: String, offsetX: Int = 0, tinted: Boolean = false, pixel: (Int, Int) -> Int) {
        val bad = expectations.mapNotNull { e ->
            val got = pixel(e.x + offsetX, e.y)
            val want = if (tinted) e.tinted else e.untinted
            val ok = if (want ushr 24 == 0) {
                got ushr 24 <= 3
            } else {
                (0 until 4).all { c -> kotlin.math.abs(((got ushr (8 * c)) and 0xFF) - ((want ushr (8 * c)) and 0xFF)) <= 3 }
            }
            if (ok) null else "(${e.x + offsetX},${e.y})=${"%08X".format(got)} want ${"%08X".format(want)}"
        }
        assertTrue("$label: $bad", bad.isEmpty())
    }
}
