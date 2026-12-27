package io.github.nativeview.i18n

import android.icu.math.BigDecimal
import android.icu.text.Collator
import android.icu.text.CompactDecimalFormat
import android.icu.text.DateFormat
import android.icu.text.DateTimePatternGenerator
import android.icu.text.DecimalFormatSymbols
import android.icu.text.NumberFormat
import android.icu.text.PluralRules
import android.icu.text.RelativeDateTimeFormatter
import android.icu.text.SimpleDateFormat
import android.icu.util.Calendar
import android.icu.util.Currency
import android.icu.util.GregorianCalendar
import android.icu.util.LocaleData
import android.icu.util.TimeZone
import android.icu.util.ULocale
import java.util.Date
import java.util.LinkedHashMap
import java.util.Locale
import kotlin.math.abs

/**
 * Real Android `android.icu.text.*` / `android.icu.util.*` formatting bridge for
 * `nativeview-i18n` (`packages/framework/i18n/src/backend/android_icu.rs`).
 *
 * Uses per-thread bounded LRU caches (`CACHE_CAPACITY = 32`) because ICU formatter instances are
 * not thread-safe. All enum discriminants match `nativeview-i18n`'s `#[repr(u8)]` ABI values.
 */
object AndroidIcuFormatter {
    private const val CACHE_CAPACITY = 32
    private const val FIELD_SEP = '\u001F'

    private data class NumberKey(
        val localeTag: String,
        val style: Int,
        val rounding: Int,
        val useGrouping: Boolean,
        val minFrac: Int,
        val maxFrac: Int,
        val currency: String
    )

    private data class DateKey(val localeTag: String, val style: Int, val isTime: Boolean)

    private class LruMap<K, V> : LinkedHashMap<K, V>(CACHE_CAPACITY + 1, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<K, V>?): Boolean =
            size > CACHE_CAPACITY
    }

    private class ThreadCaches {
        val locales = LruMap<String, ULocale>()
        val numbers = LruMap<NumberKey, NumberFormat>()
        val dates = LruMap<DateKey, DateFormat>()
        val plurals = LruMap<String, PluralRules>()
        val relatives = LruMap<String, RelativeDateTimeFormatter>()

        fun locale(tag: String): ULocale =
            locales.getOrPut(tag) { ULocale.forLanguageTag(tag) }
    }

    private val caches = ThreadLocal.withInitial { ThreadCaches() }

    /** Returns the active Android OS default locale as a BCP-47 language tag. */
    @JvmStatic
    fun systemLocale(): String = ULocale.getDefault().toLanguageTag()

    /** Returns the active Android OS default IANA timezone identifier (e.g. `"Europe/Berlin"`). */
    @JvmStatic
    fun systemTimeZone(): String = TimeZone.getDefault().id

    /** Returns all available IANA timezone identifiers known to `android.icu.util.TimeZone` joined by `\n`. */
    @JvmStatic
    fun listTimeZonesJoined(): String = TimeZone.getAvailableIDs().joinToString("\n")

    /** Resolves an IANA ID or fixed offset (`+05:30` -> `GMT+05:30`), rejecting ICU's `"Etc/Unknown"` fallback. */
    private fun resolveTimeZone(timeZoneId: String): TimeZone? {
        val trimmed = timeZoneId.trim()
        if (trimmed.isEmpty()) return null
        val icuId = if (trimmed.startsWith("+") || trimmed.startsWith("-")) "GMT$trimmed" else trimmed
        val tz = TimeZone.getTimeZone(icuId)
        if (tz.id == TimeZone.UNKNOWN_ZONE_ID && !trimmed.equals("Etc/Unknown", ignoreCase = true)) {
            return null
        }
        return tz
    }

    /** Returns `offset_secs\x1fis_dst_01\x1fabbr` for [timeZoneId] at [epochMs], or `null` if unknown. */
    @JvmStatic
    fun timeZoneOffset(timeZoneId: String, epochMs: Long): String? {
        val tz = resolveTimeZone(timeZoneId) ?: return null
        val offsets = IntArray(2)
        tz.getOffset(epochMs, false, offsets)
        val totalSecs = (offsets[0] + offsets[1]) / 1000
        val isDst = if (offsets[1] != 0) "1" else "0"
        val abbr = tz.getDisplayName(offsets[1] != 0, TimeZone.SHORT, ULocale.US)
        return "$totalSecs$FIELD_SEP$isDst$FIELD_SEP$abbr"
    }

    /** Returns all available IANA timezone identifiers known to `android.icu.util.TimeZone`. */
    @JvmStatic
    fun listTimeZones(): Array<String> = TimeZone.getAvailableIDs()

    /**
     * Formats [epochMs] in IANA timezone [timeZoneId] (`dateStyle`/`timeStyle`: `-1 = None`,
     * `0 = Short`, `1 = Medium`, `2 = Long`), optionally appending the short timezone name.
     */
    @JvmStatic
    fun formatZonedDateTime(
        localeTag: String,
        epochMs: Long,
        timeZoneId: String,
        dateStyle: Int,
        timeStyle: Int,
        showTimeZone: Boolean
    ): String? {
        val tz = resolveTimeZone(timeZoneId) ?: return null
        val uLocale = caches.get()!!.locale(localeTag)
        val mapStyle = { s: Int ->
            when (s) {
                0 -> DateFormat.SHORT
                1 -> DateFormat.MEDIUM
                2 -> DateFormat.LONG
                else -> -1
            }
        }
        val ds = mapStyle(dateStyle)
        val ts = mapStyle(timeStyle)
        val fmt: DateFormat = when {
            ds >= 0 && ts >= 0 -> DateFormat.getDateTimeInstance(ds, ts, uLocale)
            ds >= 0 -> DateFormat.getDateInstance(ds, uLocale)
            ts >= 0 -> DateFormat.getTimeInstance(ts, uLocale)
            else -> DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.MEDIUM, uLocale)
        }
        fmt.timeZone = tz
        val date = Date(epochMs)
        val base = fmt.format(date)
        return if (showTimeZone) "$base ${tz.getDisplayName(tz.inDaylightTime(date), TimeZone.SHORT, uLocale)}" else base
    }

    /** Formats [epochMs] in [timeZoneId] using a UTS #35 custom [skeleton] (e.g. `"yMMMd"`, `"EEE, MMM d"`). */
    @JvmStatic
    fun formatDateTimeSkeleton(localeTag: String, epochMs: Long, timeZoneId: String, skeleton: String): String? {
        val tz = resolveTimeZone(timeZoneId) ?: return null
        val uLocale = caches.get()!!.locale(localeTag)
        val pattern = DateTimePatternGenerator.getInstance(uLocale).getBestPattern(skeleton)
        val fmt = SimpleDateFormat(pattern, uLocale)
        fmt.timeZone = tz
        return fmt.format(Date(epochMs))
    }

    /** Formats [value] in compact decimal notation (`longStyle = false` -> short `"1.2K"`, `true` -> `"1.2 thousand"`). */
    @JvmStatic
    fun formatCompactNumber(localeTag: String, value: Double, longStyle: Boolean): String {
        val uLocale = caches.get()!!.locale(localeTag)
        val style = if (longStyle) CompactDecimalFormat.CompactStyle.LONG else CompactDecimalFormat.CompactStyle.SHORT
        return CompactDecimalFormat.getInstance(uLocale, style).format(if (value == 0.0) 0.0 else value)
    }

    /** Compares [a] and [b] using `android.icu.text.Collator` (`sensitivity`: `0=Base, 1=Accent, 2=Case, 3=Variant`). */
    @JvmStatic
    fun compareLocalized(localeTag: String, a: String, b: String, sensitivity: Int): Int {
        val col = Collator.getInstance(caches.get()!!.locale(localeTag))
        col.strength = when (sensitivity) {
            0 -> Collator.PRIMARY
            1 -> Collator.SECONDARY
            else -> Collator.TERTIARY
        }
        return col.compare(a, b).coerceIn(-1, 1)
    }

    /**
     * Evaluates CLDR plural category for `value`:
     * `kind`: `0 = Cardinal`, `1 = Ordinal`.
     * Returns `0=Zero, 1=One, 2=Two, 3=Few, 4=Many, 5=Other`, or `-1` on error.
     */
    @JvmStatic
    fun pluralCategory(localeTag: String, kind: Int, value: Double): Int {
        if (!value.isFinite()) return -1
        val tc = caches.get()!!
        val key = "$kind:$localeTag"
        val rules = tc.plurals.getOrPut(key) {
            val type = if (kind == 1) PluralRules.PluralType.ORDINAL else PluralRules.PluralType.CARDINAL
            PluralRules.forLocale(tc.locale(localeTag), type)
        }
        return when (rules.select(value)) {
            "zero" -> 0
            "one" -> 1
            "two" -> 2
            "few" -> 3
            "many" -> 4
            else -> 5
        }
    }

    /**
     * Formats [value] via `android.icu.text.NumberFormat`.
     * `style`: `0=Decimal, 1=Percent, 2=Scientific`.
     * `rounding`: `0=HalfAwayFromZero, 1=HalfEven, 2=Floor, 3=Ceiling, 4=Truncate`.
     * `minFrac`/`maxFrac`: `-1` means unset.
     */
    @JvmStatic
    fun formatNumber(
        localeTag: String,
        value: Double,
        style: Int,
        rounding: Int,
        useGrouping: Boolean,
        minFrac: Int,
        maxFrac: Int
    ): String {
        val normalized = if (value == 0.0) 0.0 else value
        val key = NumberKey(localeTag, style, rounding, useGrouping, minFrac, maxFrac, "")
        val nf = cachedNumberFormat(key)
        return nf.format(normalized)
    }

    /** Formats a 64-bit signed integer with full precision via `NumberFormat`. */
    @JvmStatic
    fun formatInteger(localeTag: String, value: Long): String {
        val key = NumberKey(localeTag, 0, 0, true, 0, 0, "")
        val nf = cachedNumberFormat(key)
        return nf.format(value)
    }

    /** Formats [amount] in ISO-4217 [currencyCode] (3 ASCII letters), or returns `null` if invalid. */
    @JvmStatic
    fun formatCurrency(localeTag: String, amount: Double, currencyCode: String): String? {
        if (currencyCode.length != 3 || !currencyCode.all { it in 'a'..'z' || it in 'A'..'Z' }) {
            return null
        }
        val upper = currencyCode.uppercase(Locale.ROOT)
        val normalized = if (amount == 0.0) 0.0 else amount
        val key = NumberKey(localeTag, 3, 0, true, -1, -1, upper)
        val nf = cachedNumberFormat(key)
        return nf.format(normalized)
    }

    /**
     * Formats UTC date [epochMs] using `DateFormat` (`style`: `0=Short, 1=Medium, 2=Long`).
     * Configures proleptic Gregorian (`gregorianChange = Long.MIN_VALUE`) for Gregorian calendars.
     */
    @JvmStatic
    fun formatDate(localeTag: String, epochMs: Long, style: Int): String {
        val tc = caches.get()!!
        val df = tc.dates.getOrPut(DateKey(localeTag, style, isTime = false)) {
            val uLocale = tc.locale(localeTag)
            val icuStyle = when (style) {
                0 -> DateFormat.SHORT
                1 -> DateFormat.MEDIUM
                else -> DateFormat.LONG
            }
            val fmt = DateFormat.getDateInstance(icuStyle, uLocale)
            val cal = fmt.calendar
            cal.timeZone = TimeZone.GMT_ZONE
            if (cal is GregorianCalendar) {
                cal.gregorianChange = Date(Long.MIN_VALUE)
            }
            fmt.timeZone = TimeZone.GMT_ZONE
            fmt
        }
        return df.format(Date(epochMs))
    }

    /**
     * Formats UTC wall-clock time (`secOfDay` in `0..86399`, `style`: `0=Short, 1=Medium`),
     * honoring BCP-47 `-u-hc-*` (`h11`/`h12`/`h23`/`h24`) overrides via `DateTimePatternGenerator`.
     */
    @JvmStatic
    fun formatTime(localeTag: String, secOfDay: Int, style: Int): String {
        val tc = caches.get()!!
        val df = tc.dates.getOrPut(DateKey(localeTag, style, isTime = true)) {
            val uLocale = tc.locale(localeTag)
            val hc = uLocale.getKeywordValue("hours")
            val hourChar = when (hc) {
                "h11" -> 'K'
                "h12" -> 'h'
                "h23" -> 'H'
                "h24" -> 'k'
                else -> null
            }
            val fmt: DateFormat = if (hourChar != null) {
                val skeleton = if (style == 0) "${hourChar}m" else "${hourChar}ms"
                val pattern = DateTimePatternGenerator.getInstance(uLocale).getBestPattern(skeleton)
                SimpleDateFormat(pattern, uLocale)
            } else {
                DateFormat.getTimeInstance(if (style == 0) DateFormat.SHORT else DateFormat.MEDIUM, uLocale)
            }
            fmt.timeZone = TimeZone.GMT_ZONE
            fmt
        }
        return df.format(Date(secOfDay.toLong() * 1000L))
    }

    /**
     * Formats numeric relative time offset (`value < 0` past, `value >= 0` future).
     * `unit`: `0=Second, 1=Minute, 2=Hour, 3=Day, 4=Week, 5=Month, 6=Year`.
     */
    @JvmStatic
    fun formatRelativeTime(localeTag: String, value: Long, unit: Int): String? {
        val relUnit = when (unit) {
            0 -> RelativeDateTimeFormatter.RelativeUnit.SECONDS
            1 -> RelativeDateTimeFormatter.RelativeUnit.MINUTES
            2 -> RelativeDateTimeFormatter.RelativeUnit.HOURS
            3 -> RelativeDateTimeFormatter.RelativeUnit.DAYS
            4 -> RelativeDateTimeFormatter.RelativeUnit.WEEKS
            5 -> RelativeDateTimeFormatter.RelativeUnit.MONTHS
            6 -> RelativeDateTimeFormatter.RelativeUnit.YEARS
            else -> return null
        }
        val tc = caches.get()!!
        val rf = tc.relatives.getOrPut(localeTag) {
            RelativeDateTimeFormatter.getInstance(tc.locale(localeTag))
        }
        val dir = if (value < 0L) {
            RelativeDateTimeFormatter.Direction.LAST
        } else {
            RelativeDateTimeFormatter.Direction.NEXT
        }
        return rf.format(abs(value.toDouble()), dir, relUnit)
    }

    /** Returns first day of week (`0=Sunday .. 6=Saturday`) via `android.icu.util.Calendar`. */
    @JvmStatic
    fun firstDayOfWeek(localeTag: String): Int {
        val uLocale = caches.get()!!.locale(localeTag)
        val fdow = Calendar.getInstance(uLocale).firstDayOfWeek
        return if (fdow in Calendar.SUNDAY..Calendar.SATURDAY) fdow - Calendar.SUNDAY else -1
    }

    /**
     * Returns `\u001F`-delimited `decimal\u001Fgrouping\u001FcurrencySymbol\u001FcurrencyCode\u001FmeasurementCode`
     * where `measurementCode` is `0=Metric, 1=Uk, 2=Us`.
     */
    @JvmStatic
    fun localeMetadata(localeTag: String): String {
        val uLocale = caches.get()!!.locale(localeTag)
        val symbols = DecimalFormatSymbols.getInstance(uLocale)
        val decimal = symbols.decimalSeparatorString ?: "."
        val grouping = symbols.groupingSeparatorString ?: ""
        val rawCode = symbols.internationalCurrencySymbol ?: ""
        val curCode = if (rawCode.length == 3 && rawCode != "XXX") rawCode else ""
        val curSym = if (curCode.isNotEmpty()) (symbols.currencySymbol ?: "") else ""
        val ms = when (LocaleData.getMeasurementSystem(uLocale)) {
            LocaleData.MeasurementSystem.US -> 2
            LocaleData.MeasurementSystem.UK -> 1
            else -> 0
        }
        return "$decimal$FIELD_SEP$grouping$FIELD_SEP$curSym$FIELD_SEP$curCode$FIELD_SEP$ms"
    }

    private fun cachedNumberFormat(key: NumberKey): NumberFormat {
        val tc = caches.get()!!
        return tc.numbers.getOrPut(key) {
            val uLocale = tc.locale(key.localeTag)
            val nf = when (key.style) {
                1 -> NumberFormat.getPercentInstance(uLocale)
                2 -> NumberFormat.getScientificInstance(uLocale)
                3 -> NumberFormat.getCurrencyInstance(uLocale).also {
                    it.currency = Currency.getInstance(key.currency)
                }
                else -> NumberFormat.getNumberInstance(uLocale)
            }
            nf.isGroupingUsed = key.useGrouping
            nf.roundingMode = when (key.rounding) {
                1 -> BigDecimal.ROUND_HALF_EVEN
                2 -> BigDecimal.ROUND_FLOOR
                3 -> BigDecimal.ROUND_CEILING
                4 -> BigDecimal.ROUND_DOWN
                else -> BigDecimal.ROUND_HALF_UP
            }
            if (key.style != 3) {
                val minF = if (key.minFrac >= 0) key.minFrac.coerceAtMost(20) else -1
                val maxF = if (key.maxFrac >= 0) key.maxFrac.coerceAtMost(20) else -1
                val defaultMax = if (key.style == 1) 0 else 3
                val effMax = when {
                    maxF >= 0 -> if (minF >= 0) maxOf(maxF, minF) else maxF
                    minF > defaultMax -> minF
                    else -> -1
                }
                if (effMax >= 0) nf.maximumFractionDigits = effMax
                if (minF >= 0) nf.minimumFractionDigits = minF
            }
            nf
        }
    }
}
