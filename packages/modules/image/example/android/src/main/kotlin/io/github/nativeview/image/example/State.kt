package io.github.nativeview.image.example

import android.graphics.Bitmap
import android.graphics.Color
import android.util.Base64
import io.github.nativeview.mediafit.generated.NvMediaFitValues
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.StandardCharsets
import kotlin.math.abs

/** Packs RGBA channels (`r` in low byte) matching Rust `ColorRgba::to_u32()` / `nv.image.tint`. */
fun packRgba(r: Int, g: Int, b: Int, a: Int = 255): Int =
    (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)

val STAGE_BACKDROP_RGBA: Int = packRgba(11, 17, 32)
val STAGE_BACKDROP_ARGB: Int = Color.rgb(11, 17, 32)

enum class ShowcasePreset(
    val resId: Int,
    val label: String,
    val naturalWidth: Int,
    val naturalHeight: Int,
    val altSubject: String,
) {
    LandscapeBands(1, "Landscape 2:1", 64, 32, "Landscape 2:1 color bands (64x32)"),
    PortraitBars(2, "Portrait 1:2", 32, 64, "Portrait 1:2 color bars (32x64)"),
    PixelSprite(3, "8x8 Sprite", 8, 8, "8x8 pixel-art gem sprite"),
    AlphaBadge(4, "Alpha Badge", 32, 32, "Alpha-transparent diamond badge (32x32)"),
}

enum class ShowcaseFit(val label: String, val wireValue: Int) {
    Cover("Cover", NvMediaFitValues.ImageFit.COVER),
    Contain("Contain", NvMediaFitValues.ImageFit.CONTAIN),
    Fill("Fill", NvMediaFitValues.ImageFit.FILL),
    None("None", NvMediaFitValues.ImageFit.NONE),
    ScaleDown("ScaleDown", NvMediaFitValues.ImageFit.SCALE_DOWN),
}

enum class ShowcaseSampling(val label: String, val wireValue: Int) {
    Auto("Auto", NvMediaFitValues.ImageSampling.AUTO),
    Nearest("Nearest", NvMediaFitValues.ImageSampling.NEAREST),
    Linear("Linear", NvMediaFitValues.ImageSampling.LINEAR),
    High("High", NvMediaFitValues.ImageSampling.HIGH),
}

enum class ShowcaseTint(val label: String, val rgba: Int?) {
    Original("Original", null),
    Cyan("Cyan", packRgba(56, 189, 248)),
    Amber("Amber", packRgba(251, 191, 36)),
    Rose("Rose", packRgba(244, 63, 94)),
}

enum class ShowcaseStage(val label: String, val widthDp: Float, val heightDp: Float) {
    Landscape("240x150", 240f, 150f),
    Square("180x180", 180f, 180f),
    Portrait("130x190", 130f, 190f),
    Compact("48x48", 48f, 48f),
}

data class ShowcaseConfig(
    val preset: ShowcasePreset = ShowcasePreset.LandscapeBands,
    val fit: ShowcaseFit = ShowcaseFit.Contain,
    val sampling: ShowcaseSampling = ShowcaseSampling.Auto,
    val tint: ShowcaseTint = ShowcaseTint.Original,
    val stage: ShowcaseStage = ShowcaseStage.Square,
    val rounded: Boolean = false,
) {
    val cornerRadiusDp: Float
        get() = if (rounded) 18f else 0f

    val altText: String
        get() = "${preset.altSubject} — ${fit.label} / ${sampling.label} / ${tint.label}"
}

data class PresetAsset(
    val pngBytes: ByteArray,
    val dataUri: String,
    val encodedResource: ByteBuffer,
    val uriResource: ByteBuffer,
)

object PresetAssets {
    private val cache = HashMap<ShowcasePreset, PresetAsset>()

    @Synchronized
    fun assetFor(preset: ShowcasePreset): PresetAsset =
        cache.getOrPut(preset) { buildAsset(preset) }

    private fun buildAsset(preset: ShowcasePreset): PresetAsset {
        val w = preset.naturalWidth
        val h = preset.naturalHeight
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        when (preset) {
            ShowcasePreset.LandscapeBands -> {
                for (y in 0 until h) {
                    for (x in 0 until w) {
                        val c = when {
                            x < 8 -> Color.rgb(249, 115, 22)
                            x >= w - 8 -> Color.rgb(168, 85, 247)
                            y == h / 2 || x == w / 2 -> Color.rgb(248, 250, 252)
                            y < h / 2 && x < w / 2 -> Color.rgb(16, 185, 129)
                            y < h / 2 -> Color.rgb(56, 189, 248)
                            x < w / 2 -> Color.rgb(251, 191, 36)
                            else -> Color.rgb(244, 63, 94)
                        }
                        bmp.setPixel(x, y, c)
                    }
                }
            }
            ShowcasePreset.PortraitBars -> {
                for (y in 0 until h) {
                    for (x in 0 until w) {
                        val c = when {
                            y < 8 -> Color.rgb(250, 204, 21)
                            y >= h - 8 -> Color.rgb(236, 72, 153)
                            else -> when ((x * 4) / w) {
                                0 -> Color.rgb(34, 211, 238)
                                1 -> Color.rgb(99, 102, 241)
                                2 -> Color.rgb(52, 211, 153)
                                else -> Color.rgb(251, 146, 60)
                            }
                        }
                        bmp.setPixel(x, y, c)
                    }
                }
            }
            ShowcasePreset.PixelSprite -> {
                val grid = arrayOf(
                    intArrayOf(0, 0, 1, 1, 1, 1, 0, 0),
                    intArrayOf(0, 1, 2, 2, 3, 3, 1, 0),
                    intArrayOf(1, 2, 4, 2, 3, 4, 3, 1),
                    intArrayOf(1, 2, 2, 4, 4, 3, 3, 1),
                    intArrayOf(1, 3, 3, 4, 4, 2, 2, 1),
                    intArrayOf(1, 3, 4, 3, 2, 4, 2, 1),
                    intArrayOf(0, 1, 3, 3, 2, 2, 1, 0),
                    intArrayOf(0, 0, 1, 1, 1, 1, 0, 0),
                )
                for (y in 0 until 8) {
                    for (x in 0 until 8) {
                        val c = when (grid[y][x]) {
                            1 -> Color.rgb(30, 41, 59)
                            2 -> Color.rgb(56, 189, 248)
                            3 -> Color.rgb(244, 63, 94)
                            4 -> Color.rgb(250, 204, 21)
                            else -> Color.rgb(248, 250, 252)
                        }
                        bmp.setPixel(x, y, c)
                    }
                }
            }
            ShowcasePreset.AlphaBadge -> {
                val half = w / 2
                for (y in 0 until h) {
                    for (x in 0 until w) {
                        val dist = abs(x - half) + abs(y - half)
                        val c = when {
                            dist <= 6 -> Color.argb(255, 248, 250, 252)
                            dist <= 12 -> Color.argb(255, 226, 232, 240)
                            dist <= 14 -> Color.argb(220, 148, 163, 184)
                            else -> Color.TRANSPARENT
                        }
                        bmp.setPixel(x, y, c)
                    }
                }
            }
        }
        val out = ByteArrayOutputStream()
        bmp.compress(Bitmap.CompressFormat.PNG, 100, out)
        bmp.recycle()
        val png = out.toByteArray()
        val uri = "data:image/png;base64," + Base64.encodeToString(png, Base64.NO_WRAP)
        return PresetAsset(
            pngBytes = png,
            dataUri = uri,
            encodedResource = encodeImageSrc(1, png),
            uriResource = encodeImageSrc(0, uri.toByteArray(StandardCharsets.UTF_8)),
        )
    }

    private fun encodeImageSrc(tag: Int, payload: ByteArray): ByteBuffer {
        val padded = (payload.size + 3) and 3.inv()
        val buf = ByteBuffer.allocateDirect(8 + padded).order(ByteOrder.LITTLE_ENDIAN)
        buf.putInt(tag)
        buf.putInt(payload.size)
        buf.put(payload)
        while (buf.position() < 8 + padded) {
            buf.put(0.toByte())
        }
        buf.flip()
        return buf
    }
}
