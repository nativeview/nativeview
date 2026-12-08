package io.github.nativeview.nativecomponent.example

import io.github.nativeview.host.BinReader
import io.github.nativeview.host.BinWriter
import io.github.nativeview.modules.nativecomponent.NvNativeComponentSupport

/**
 * Decoded `RatingCard` props matching `specs/RatingCardNativeComponent.ts`.
 *
 * `accentColor` is packed in engine RGBA word order (`r | g << 8 | b << 16 | a << 24`).
 */
data class RatingCardProps(
    val title: String = "RatingCard",
    val rating: Int = 3,
    val maxRating: Int = 5,
    val interactive: Boolean = true,
    val variant: String = VARIANT_DETAILED,
    val accentColor: Long = AccentPreset.Amber.rgba,
    val highlightOpacity: Double = 1.0,
) {
    val isCompact: Boolean
        get() = variant == VARIANT_COMPACT

    companion object {
        const val VARIANT_DETAILED: String = "detailed"
        const val VARIANT_COMPACT: String = "compact"
    }
}

/** Decoded payload for `RatingCard`'s `onRate` custom event. */
data class RatingCardRateEvent(
    val rating: Int,
    val previousRating: Int,
    val source: String,
)

/**
 * Single-sourced `NvBinValue` props and custom event codec for `RatingCard` and
 * `LegacyUnregisteredBanner`, built directly on `BinWriter`, `BinReader`, and
 * `NvNativeComponentSupport.encodePropsWords`.
 */
object ShowcaseCodec {
    fun encodeRatingCardPropsWords(props: RatingCardProps): ByteArray {
        val w = BinWriter(192)
        val m = w.beginMap(7)
        w.writeMapKey("title")
        w.writeStr(props.title)
        w.writeMapKey("rating")
        w.writeI64(props.rating.toLong())
        w.writeMapKey("maxRating")
        w.writeI64(props.maxRating.toLong())
        w.writeMapKey("interactive")
        w.writeBool(props.interactive)
        w.writeMapKey("variant")
        w.writeStr(props.variant)
        w.writeMapKey("accentColor")
        w.writeI64(props.accentColor)
        w.writeMapKey("highlightOpacity")
        w.writeF64(props.highlightOpacity)
        w.end(m)
        return NvNativeComponentSupport.encodePropsWords(w.toByteArray())
    }

    fun decodeRatingCardProps(bytes: ByteArray): RatingCardProps {
        var title = "RatingCard"
        var rating = 3
        var maxRating = 5
        var interactive = true
        var variant = RatingCardProps.VARIANT_DETAILED
        var accentColor = AccentPreset.Amber.rgba
        var highlightOpacity = 1.0

        if (bytes.isNotEmpty()) {
            val r = BinReader(bytes)
            val m = r.beginMap()
            repeat(m.count) {
                when (r.readMapKey()) {
                    "title" -> title = r.readStr()
                    "rating" -> rating = r.readI64().coerceIn(0L, 20L).toInt()
                    "maxRating" -> maxRating = r.readI64().coerceIn(1L, 20L).toInt()
                    "interactive" -> interactive = r.readBool()
                    "variant" -> variant = r.readStr()
                    "accentColor" -> {
                        if (!r.readNull()) {
                            accentColor = r.readI64() and 0xFFFFFFFFL
                        }
                    }
                    "highlightOpacity" -> {
                        val v = r.readF64()
                        if (v.isFinite()) {
                            highlightOpacity = v.coerceIn(0.15, 1.0)
                        }
                    }
                    else -> r.skipValue()
                }
            }
            r.end(m)
        }

        return RatingCardProps(
            title = title,
            rating = rating.coerceIn(0, maxRating),
            maxRating = maxRating,
            interactive = interactive,
            variant = variant,
            accentColor = accentColor,
            highlightOpacity = highlightOpacity,
        )
    }

    fun encodeRateEvent(rating: Int, previousRating: Int, source: String): ByteArray {
        val w = BinWriter(96)
        val m = w.beginMap(3)
        w.writeMapKey("rating")
        w.writeI64(rating.toLong())
        w.writeMapKey("previousRating")
        w.writeI64(previousRating.toLong())
        w.writeMapKey("source")
        w.writeStr(source)
        w.end(m)
        return w.toByteArray()
    }

    fun decodeRateEvent(bytes: ByteArray): RatingCardRateEvent {
        var rating = 0
        var previousRating = 0
        var source = "unknown"

        if (bytes.isNotEmpty()) {
            val r = BinReader(bytes)
            val m = r.beginMap()
            repeat(m.count) {
                when (r.readMapKey()) {
                    "rating" -> rating = r.readI64().toInt()
                    "previousRating" -> previousRating = r.readI64().toInt()
                    "source" -> source = r.readStr()
                    else -> r.skipValue()
                }
            }
            r.end(m)
        }

        return RatingCardRateEvent(
            rating = rating,
            previousRating = previousRating,
            source = source,
        )
    }

    fun encodeBannerPropsWords(reason: String, label: String): ByteArray {
        val w = BinWriter(96)
        val m = w.beginMap(2)
        w.writeMapKey("reason")
        w.writeStr(reason)
        w.writeMapKey("label")
        w.writeStr(label)
        w.end(m)
        return NvNativeComponentSupport.encodePropsWords(w.toByteArray())
    }
}
