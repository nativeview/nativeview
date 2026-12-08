package io.github.nativeview.nativecomponent.example

import java.util.Locale

const val RATING_CARD_COMPONENT: String = "RatingCard"
const val UNREGISTERED_BANNER_COMPONENT: String = "LegacyUnregisteredBanner"
const val EVENT_ON_RATE: String = "onRate"
const val EVENT_ON_RESET: String = "onReset"
const val EVENT_SOURCE_ANDROID_VIEWS: String = "android_views"

val TITLE_PRESETS: List<String> = listOf(
    "Release Readiness",
    "Audio Engine Latency",
    "Offline Sync Reliability",
)

/** Accent color presets packed in engine RGBA word order (`r | g << 8 | b << 16 | a << 24`). */
enum class AccentPreset(val label: String, val rgba: Long) {
    Amber("Amber", 0xFF0B9EF5L),
    Emerald("Emerald", 0xFF81B910L),
    Sky("Sky", 0xFFF8BD38L),
}

/** Pure immutable showcase state driving both the `NvSceneView` props and live telemetry. */
data class ShowcaseState(
    val titleIndex: Int = 0,
    val rating: Int = 3,
    val maxRating: Int = 5,
    val interactive: Boolean = true,
    val variant: String = RatingCardProps.VARIANT_DETAILED,
    val accent: AccentPreset = AccentPreset.Amber,
    val highlightOpacity: Double = 1.0,
    val rateEventCount: Int = 0,
    val resetEventCount: Int = 0,
    val lastEvent: String = "(none)",
    val lastOp: String = "Initialized",
) {
    val title: String
        get() = TITLE_PRESETS[Math.floorMod(titleIndex, TITLE_PRESETS.size)]

    fun toRatingCardProps(): RatingCardProps = RatingCardProps(
        title = title,
        rating = rating,
        maxRating = maxRating,
        interactive = interactive,
        variant = variant,
        accentColor = accent.rgba,
        highlightOpacity = highlightOpacity,
    )

    fun toggleInteractive(): ShowcaseState {
        val next = !interactive
        return copy(
            interactive = next,
            highlightOpacity = if (next) 1.0 else 0.55,
            lastOp = "Interactive -> $next",
        )
    }

    fun cycleVariant(): ShowcaseState {
        val next = if (variant == RatingCardProps.VARIANT_DETAILED) {
            RatingCardProps.VARIANT_COMPACT
        } else {
            RatingCardProps.VARIANT_DETAILED
        }
        return copy(
            variant = next,
            lastOp = "Variant -> $next",
        )
    }

    fun cycleTitle(): ShowcaseState {
        val nextIndex = (titleIndex + 1) % TITLE_PRESETS.size
        val nextTitle = TITLE_PRESETS[nextIndex]
        return copy(
            titleIndex = nextIndex,
            lastOp = "Title -> $nextTitle",
        )
    }

    fun selectAccent(preset: AccentPreset): ShowcaseState = copy(
        accent = preset,
        lastOp = "Accent -> ${preset.label}",
    )

    fun cycleAccent(): ShowcaseState {
        val values = AccentPreset.entries
        return selectAccent(values[(accent.ordinal + 1) % values.size])
    }

    fun onHostRate(event: RatingCardRateEvent): ShowcaseState {
        val clamped = event.rating.coerceIn(0, maxRating)
        val detail = "onRate(rating=$clamped, prev=${event.previousRating}, source=${event.source})"
        return copy(
            rating = clamped,
            rateEventCount = rateEventCount + 1,
            lastEvent = detail,
            lastOp = "Host $detail",
        )
    }

    fun onHostReset(): ShowcaseState = copy(
        rating = 0,
        resetEventCount = resetEventCount + 1,
        lastEvent = "onReset(rating -> 0)",
        lastOp = "Host onReset",
    )

    fun propsSummary(): String = String.format(
        Locale.US,
        "Props: title=\"%s\" | rating=%d/%d | interactive=%s | variant=%s | accent=%s | opacity=%.2f",
        title,
        rating,
        maxRating,
        interactive,
        variant,
        accent.label,
        highlightOpacity,
    )

    fun eventsSummary(): String =
        "Host Events: onRate=$rateEventCount | onReset=$resetEventCount | Last: $lastEvent"
}
