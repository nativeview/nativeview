package io.github.nativeview.modules.nativecomponent

import io.github.nativeview.host.BinReader
import io.github.nativeview.host.BinWriter
import java.util.Locale

/** Shared `RatingCard` `NvBinValue` props/event test codec for Android Views and Compose suites. */
object RatingCardTestCodec {
    fun encodePropsWords(
        title: String,
        rating: Int,
        maxRating: Int = 5,
        interactive: Boolean,
        variant: String,
        accentColor: Long,
        highlightOpacity: Double,
    ): ByteArray {
        val w = BinWriter(160)
        val m = w.beginMap(7)
        w.writeMapKey("title"); w.writeStr(title)
        w.writeMapKey("rating"); w.writeI64(rating.toLong())
        w.writeMapKey("maxRating"); w.writeI64(maxRating.toLong())
        w.writeMapKey("interactive"); w.writeBool(interactive)
        w.writeMapKey("variant"); w.writeStr(variant)
        w.writeMapKey("accentColor"); w.writeI64(accentColor)
        w.writeMapKey("highlightOpacity"); w.writeF64(highlightOpacity)
        w.end(m)
        return NvNativeComponentSupport.encodePropsWords(w.toByteArray())
    }

    fun decodeSummary(bytes: ByteArray): String {
        var title = "RatingCard"
        var rating = 3L
        var maxRating = 5L
        var interactive = true
        var variant = "detailed"
        var accentColor = 0xFF0B9EF5L
        var highlightOpacity = 1.0
        if (bytes.isNotEmpty()) {
            val r = BinReader(bytes)
            val m = r.beginMap()
            repeat(m.count) {
                when (r.readMapKey()) {
                    "title" -> title = r.readStr()
                    "rating" -> rating = r.readI64()
                    "maxRating" -> maxRating = r.readI64()
                    "interactive" -> interactive = r.readBool()
                    "variant" -> variant = r.readStr()
                    "accentColor" -> accentColor = r.readI64() and 0xFFFFFFFFL
                    "highlightOpacity" -> highlightOpacity = r.readF64()
                    else -> r.skipValue()
                }
            }
            r.end(m)
        }
        val accentHex = String.format(Locale.US, "%08x", accentColor)
        val opacityStr = String.format(Locale.US, "%.2f", highlightOpacity)
        return "$title [$rating/$maxRating] $variant ${if (interactive) "interactive" else "readonly"} accent=$accentHex opacity=$opacityStr"
    }

    fun encodeRateEvent(rating: Long, previousRating: Long, source: String): ByteArray {
        val w = BinWriter(64)
        val m = w.beginMap(3)
        w.writeMapKey("rating"); w.writeI64(rating)
        w.writeMapKey("previousRating"); w.writeI64(previousRating)
        w.writeMapKey("source"); w.writeStr(source)
        w.end(m)
        return w.toByteArray()
    }

    fun decodeRateEvent(bytes: ByteArray): Map<String, Any> {
        val r = BinReader(bytes)
        val em = r.beginMap()
        val fields = HashMap<String, Any>()
        repeat(em.count) {
            when (val k = r.readMapKey()) {
                "rating", "previousRating" -> fields[k] = r.readI64()
                "source" -> fields[k] = r.readStr()
                else -> r.skipValue()
            }
        }
        r.end(em)
        return fields
    }
}
