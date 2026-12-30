package io.github.nativeview.print

import io.github.nativeview.hybrid.Orientation
import io.github.nativeview.hybrid.PaperSize
import io.github.nativeview.hybrid.PrintOptions

private const val MAX_PDF_BYTES = 64 * 1024 * 1024
private const val MAX_HTML_BYTES = 16 * 1024 * 1024

/**
 * The rules of `nativeview_print::validate` for the Android host, which is also called without the
 * Rust client. The tests replay `tests/fixtures/validation.tsv`, as every host does.
 */
internal object PrintRules {
    /** The sheet in points as it is printed, orientation applied. */
    private fun pageSize(options: PrintOptions): Pair<Double, Double> {
        val (width, height) = when (options.paperSize) {
            PaperSize.A4 -> 595.28 to 841.89
            PaperSize.Letter -> 612.0 to 792.0
            PaperSize.Legal -> 612.0 to 1008.0
            PaperSize.A5 -> 419.53 to 595.28
            PaperSize.Custom -> options.customWidthPt to options.customHeightPt
        }
        return if (options.orientation == Orientation.Landscape) height to width else width to height
    }

    fun acceptsOptions(options: PrintOptions): Boolean {
        val m = options.margins
        val (width, height) = pageSize(options)
        // A range contains no NaN.
        return options.copies in 1..999 &&
            listOf(m.topPt, m.rightPt, m.bottomPt, m.leftPt).all { it in 0.0..6480.0 } &&
            width in 72.0..14400.0 && height in 72.0..14400.0 &&
            m.leftPt + m.rightPt < width && m.topPt + m.bottomPt < height &&
            acceptsPageRanges(options.pageRanges)
    }

    /** Pages and ascending ranges of pages, separated by commas. Nothing means every page. */
    fun acceptsPageRanges(ranges: String): Boolean = ranges.all(::isSpace) || ranges.split(',').all { token ->
        val ends = token.split('-', limit = 2).map(::page)
        ends.first() in 1L..ends.last()
    }

    /** The size of the payload and its version, which a line end, a space or a comment ends. */
    fun acceptsPdf(bytes: ByteArray): Boolean = bytes.size in 9..MAX_PDF_BYTES &&
        Regex("%PDF-[0-9]\\.[0-9][\\t\\n\\r %]").matches(String(bytes, 0, 9, Charsets.ISO_8859_1))

    fun acceptsHtml(html: String): Boolean = !html.all(::isSpace) && utf8Size(html) <= MAX_HTML_BYTES

    /** The whitespace of HTML, which is what every host trims. */
    private fun isSpace(ch: Char) = ch in " \t\n\u000C\r"

    /** A page number from 1 to 4294967295, or 0. */
    private fun page(text: String): Long {
        val digits = text.trim(::isSpace)
        if (digits.isEmpty() || digits.any { it !in '0'..'9' }) return 0
        return digits.trimStart('0').toLongOrNull()?.takeIf { it <= 0xFFFFFFFFL } ?: 0
    }

    /** What `text` takes in UTF-8, without encoding it. Each half of a surrogate pair counts two. */
    private fun utf8Size(text: String): Long = text.sumOf { ch ->
        if (ch < '\u0080') 1L else if (ch < '\u0800' || ch.isSurrogate()) 2L else 3L
    }
}
