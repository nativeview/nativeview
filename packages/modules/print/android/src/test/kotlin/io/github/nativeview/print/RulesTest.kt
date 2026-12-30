package io.github.nativeview.print

import io.github.nativeview.hybrid.ColorMode
import io.github.nativeview.hybrid.DuplexMode
import io.github.nativeview.hybrid.Orientation
import io.github.nativeview.hybrid.PageMargins
import io.github.nativeview.hybrid.PaperSize
import io.github.nativeview.hybrid.PrintOptions
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import java.io.File

/** Replays the validation vectors every print host shares. */
class RulesTest {
    private val vectors = generateSequence(File("").absoluteFile, File::getParentFile)
        .map { File(it, "packages/modules/print/tests/fixtures/validation.tsv") }.first(File::isFile)

    private fun options(fields: String): PrintOptions {
        val n = fields.split(' ').map { it.replace("nan", "NaN").replace("inf", "Infinity").toDouble() }
        return PrintOptions(
            jobName = "", paperSize = PaperSize.fromRaw(n[1].toInt()), customWidthPt = n[2], customHeightPt = n[3],
            orientation = Orientation.fromRaw(n[4].toInt()), colorMode = ColorMode.Color, duplex = DuplexMode.None,
            margins = PageMargins(n[5], n[6], n[7], n[8]), copies = n[0].toInt(), printBackgrounds = true, pageRanges = "",
        )
    }

    @Test
    fun sharedVectorsHold() {
        val lines = vectors.readLines().filter { it.isNotEmpty() && !it.startsWith("#") }
        assertTrue(lines.size > 90)
        for (line in lines) {
            val (kind, raw, expected) = line.split('\t')
            val input = Regex("""\\u\{([0-9A-F]+)}""").replace(raw) { String(Character.toChars(it.groupValues[1].toInt(16))) }
            val accepted = when (kind) {
                "pdf" -> PrintRules.acceptsPdf(input.toByteArray())
                "html" -> PrintRules.acceptsHtml(input)
                "ranges" -> PrintRules.acceptsPageRanges(input)
                else -> PrintRules.acceptsOptions(options(input))
            }
            assertEquals(expected == "ok", accepted, line)
        }
    }

    @Test
    fun payloadsAreBounded() {
        val head = "%PDF-1.4\n".toByteArray()
        assertTrue(PrintRules.acceptsPdf(head.copyOf(64 * 1024 * 1024)))
        assertFalse(PrintRules.acceptsPdf(head.copyOf(64 * 1024 * 1024 + 1)))
        // Two, three and four bytes in UTF-8.
        for ((text, size) in listOf("a" to 1, "\u00E9" to 2, "\u20AC" to 3, "\uD83D\uDE80" to 4)) {
            val fits = text.repeat(16 * 1024 * 1024 / size)
            assertTrue(PrintRules.acceptsHtml(fits))
            assertFalse(PrintRules.acceptsHtml(fits + text))
        }
    }
}
