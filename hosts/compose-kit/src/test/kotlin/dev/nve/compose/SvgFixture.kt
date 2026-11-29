package dev.nve.compose

import org.junit.Assert.assertTrue
import java.io.File

/**
 * Shared cross-host `nve.svg` fixture (`packages/modules/svg/tests/fixtures`): the canonical
 * `native_paint.svgpic` bytes and the pixels every native renderer must produce for them.
 */
object SvgFixture {
    private val dir = File(System.getProperty("nve.svg.fixtures", "../../packages/modules/svg/tests/fixtures"))

    val picture: ByteArray get() = File(dir, "native_paint.svgpic").readBytes()

    /** `(x, y, argb)` of a 100x100 untinted render (`argb == 0`: untouched). */
    val expectations: List<Triple<Int, Int, Int>>
        get() = File(dir, "native_paint.expect").readLines()
            .filter { it.isNotBlank() && !it.startsWith("#") }
            .map { line ->
                val (x, y, hex) = line.trim().split(" ")
                val rgba = hex.toLong(16).toInt()
                Triple(x.toInt(), y.toInt(), (rgba ushr 8) or (rgba shl 24))
            }

    /** Packs `(r, g, b, a)` like the `nve.svg` tint word (`r | g << 8 | b << 16 | a << 24`). */
    fun packTint(r: Int, g: Int, b: Int, a: Int = 255): Int = r or (g shl 8) or (b shl 16) or (a shl 24)

    /**
     * Checks `pixel(x, y) -> argb` against every expectation shifted by [offsetX]; painted pixels
     * are expected in [tintArgb] when set. Tolerance ±3 per channel; untouched means alpha <= 3.
     */
    fun check(label: String, offsetX: Int = 0, tintArgb: Int? = null, pixel: (Int, Int) -> Int) {
        val bad = expectations.mapNotNull { (x, y, argb) ->
            val got = pixel(x + offsetX, y)
            val want = if (argb ushr 24 != 0 && tintArgb != null) tintArgb else argb
            val ok = if (want ushr 24 == 0) {
                got ushr 24 <= 3
            } else {
                (0 until 4).all { c -> kotlin.math.abs(((got ushr (8 * c)) and 0xFF) - ((want ushr (8 * c)) and 0xFF)) <= 3 }
            }
            if (ok) null else "(${x + offsetX},$y)=${"%08X".format(got)} want ${"%08X".format(want)}"
        }
        assertTrue("$label: $bad", bad.isEmpty())
    }
}
