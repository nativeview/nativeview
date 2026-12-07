package io.github.nativeview.i18n

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Robolectric SDK 34 verification of [AndroidIcuFormatter] against real `android.icu.*`. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class FormatterTest {
    @Test
    fun systemLocaleAndPluralRulesMatchCldr() {
        assertTrue(AndroidIcuFormatter.systemLocale().isNotEmpty())

        // English cardinal & ordinal.
        assertEquals(1, AndroidIcuFormatter.pluralCategory("en-US", 0, 1.0)) // one
        assertEquals(5, AndroidIcuFormatter.pluralCategory("en-US", 0, 2.0)) // other
        assertEquals(1, AndroidIcuFormatter.pluralCategory("en-US", 1, 1.0)) // 1st -> one
        assertEquals(2, AndroidIcuFormatter.pluralCategory("en-US", 1, 2.0)) // 2nd -> two
        assertEquals(3, AndroidIcuFormatter.pluralCategory("en-US", 1, 3.0)) // 3rd -> few
        assertEquals(5, AndroidIcuFormatter.pluralCategory("en-US", 1, 4.0)) // 4th -> other

        // Polish cardinal (one / few / many).
        assertEquals(1, AndroidIcuFormatter.pluralCategory("pl-PL", 0, 1.0))
        assertEquals(3, AndroidIcuFormatter.pluralCategory("pl-PL", 0, 2.0))
        assertEquals(4, AndroidIcuFormatter.pluralCategory("pl-PL", 0, 5.0))

        // Arabic cardinal (zero / one / two / few / many / other).
        assertEquals(0, AndroidIcuFormatter.pluralCategory("ar-EG", 0, 0.0))
        assertEquals(1, AndroidIcuFormatter.pluralCategory("ar-EG", 0, 1.0))
        assertEquals(2, AndroidIcuFormatter.pluralCategory("ar-EG", 0, 2.0))
        assertEquals(3, AndroidIcuFormatter.pluralCategory("ar-EG", 0, 5.0))
        assertEquals(4, AndroidIcuFormatter.pluralCategory("ar-EG", 0, 15.0))
        assertEquals(5, AndroidIcuFormatter.pluralCategory("ar-EG", 0, 100.0))

        // Non-finite input returns -1.
        assertEquals(-1, AndroidIcuFormatter.pluralCategory("en-US", 0, Double.NaN))
    }

    @Test
    fun numbersIntegersCurrenciesAndRoundingModes() {
        assertEquals("1,234.56", AndroidIcuFormatter.formatNumber("en-US", 1234.56, 0, 0, true, -1, -1))
        assertEquals("1234.56", AndroidIcuFormatter.formatNumber("en-US", 1234.56, 0, 0, false, -1, -1))
        assertEquals("1.234,56", AndroidIcuFormatter.formatNumber("de-DE", 1234.56, 0, 0, true, -1, -1))
        assertEquals("0", AndroidIcuFormatter.formatNumber("en-US", -0.0, 0, 0, true, 0, 0))
        assertEquals("25%", AndroidIcuFormatter.formatNumber("en-US", 0.25, 1, 0, true, 0, 0))

        // Rounding modes on 2.5 and -1.2.
        assertEquals("3", AndroidIcuFormatter.formatNumber("en-US", 2.5, 0, 0, false, 0, 0)) // HalfAwayFromZero
        assertEquals("2", AndroidIcuFormatter.formatNumber("en-US", 2.5, 0, 1, false, 0, 0)) // HalfEven
        assertEquals("-2", AndroidIcuFormatter.formatNumber("en-US", -1.2, 0, 2, false, 0, 0)) // Floor
        assertEquals("2", AndroidIcuFormatter.formatNumber("en-US", 1.2, 0, 3, false, 0, 0)) // Ceiling
        assertEquals("1", AndroidIcuFormatter.formatNumber("en-US", 1.9, 0, 4, false, 0, 0)) // Truncate

        // Numbering system extension `-u-nu-arab`.
        val arab = AndroidIcuFormatter.formatNumber("ar-EG-u-nu-arab", 1234.0, 0, 0, false, 0, 0)
        assertTrue("expected Arabic-Indic digits, got: $arab", arab.contains('١'))

        // Full 64-bit integer precision beyond f64's 53-bit significand.
        assertEquals("9,223,372,036,854,775,807", AndroidIcuFormatter.formatInteger("en-US", Long.MAX_VALUE))
        assertEquals("-9,223,372,036,854,775,808", AndroidIcuFormatter.formatInteger("en-US", Long.MIN_VALUE))

        // Currencies (2-decimal USD/EUR, 0-decimal JPY, 3-decimal KWD, invalid code rejection).
        assertEquals("$1,299.50", AndroidIcuFormatter.formatCurrency("en-US", 1299.5, "usd"))
        val eurDe = AndroidIcuFormatter.formatCurrency("de-DE", 1299.5, "EUR")!!
        assertTrue(eurDe.contains("1.299,50") && eurDe.contains("€"))
        val jpy = AndroidIcuFormatter.formatCurrency("ja-JP", 1500.0, "JPY")!!
        assertFalse("JPY should have 0 decimals: $jpy", jpy.contains('.'))
        val kwd = AndroidIcuFormatter.formatCurrency("en-US", 12.5, "KWD")!!
        assertTrue("KWD should have 3 decimals: $kwd", kwd.contains("12.500"))
        assertNull(AndroidIcuFormatter.formatCurrency("en-US", 10.0, "BAD1"))
    }

    @Test
    fun datesTimesRelativeTimeFirstWeekdayAndLocaleMetadata() {
        // 2026-03-15 UTC = 20527 days * 86_400_000 ms
        val mar15 = 20_527L * 86_400_000L
        val enLong = AndroidIcuFormatter.formatDate("en-US", mar15, 2)
        assertTrue("expected March 15, 2026: $enLong", enLong.contains("March") && enLong.contains("15") && enLong.contains("2026"))
        val deShort = AndroidIcuFormatter.formatDate("de-DE", mar15, 0)
        assertTrue("expected 15.03.26 or 15.03.2026: $deShort", deShort.contains("15.03."))

        // Proleptic Gregorian pre-1582 date (1500-01-01 = -171664 days since epoch) must not shift to Julian.
        val pre1582 = -171_664L * 86_400_000L
        val julianCheck = AndroidIcuFormatter.formatDate("en-US", pre1582, 2)
        assertTrue("expected January 1, 1500: $julianCheck", julianCheck.contains("January") && julianCheck.contains("1500"))

        // Time with `-u-hc-h23` vs `-u-hc-h12` at 14:30:05.
        val sec = 14 * 3600 + 30 * 60 + 5
        val t24 = AndroidIcuFormatter.formatTime("en-US-u-hc-h23", sec, 0)
        assertTrue("expected 14:30 for h23: $t24", t24.contains("14") && t24.contains("30"))
        val t12 = AndroidIcuFormatter.formatTime("de-DE-u-hc-h12", sec, 0)
        assertTrue("expected 2:30 for h12: $t12", t12.contains("2") && t12.contains("30"))

        // Relative time past & future.
        val relPast = AndroidIcuFormatter.formatRelativeTime("en-US", -3L, 3)!!
        assertTrue("expected 3 days ago: $relPast", relPast.contains("3") && relPast.contains("day"))
        val relFuture = AndroidIcuFormatter.formatRelativeTime("de-DE", 2L, 2)!!
        assertTrue("expected in 2 Stunden: $relFuture", relFuture.contains("2") && relFuture.contains("Stund"))
        assertNull(AndroidIcuFormatter.formatRelativeTime("en-US", 1L, 99))

        // First day of week (`0=Sunday`, `1=Monday`).
        assertEquals(0, AndroidIcuFormatter.firstDayOfWeek("en-US"))
        assertEquals(1, AndroidIcuFormatter.firstDayOfWeek("de-DE"))

        // Locale metadata `\u001F`-delimited format.
        val usParts = AndroidIcuFormatter.localeMetadata("en-US").split('\u001F')
        assertEquals(5, usParts.size)
        assertEquals(".", usParts[0])
        assertEquals(",", usParts[1])
        assertEquals("$", usParts[2])
        assertEquals("USD", usParts[3])
        assertEquals("2", usParts[4]) // US

        val gbParts = AndroidIcuFormatter.localeMetadata("en-GB").split('\u001F')
        assertEquals("1", gbParts[4]) // UK

        val deParts = AndroidIcuFormatter.localeMetadata("de-DE").split('\u001F')
        assertEquals(",", deParts[0])
        assertEquals(".", deParts[1])
        assertEquals("EUR", deParts[3])
        assertEquals("0", deParts[4]) // Metric
        assertNotNull(deParts[2])
    }
}
