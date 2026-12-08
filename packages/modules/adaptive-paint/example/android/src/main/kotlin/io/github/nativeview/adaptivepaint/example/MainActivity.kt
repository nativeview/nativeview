package io.github.nativeview.adaptivepaint.example

import android.app.Activity
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.view.Gravity
import android.view.View
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import io.github.nativeview.host.Rgba
import io.github.nativeview.modules.adaptivepaint.AdaptivePaintResolver
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.AdaptivePaint
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.Values.SystemColor
import kotlin.math.roundToInt

/**
 * Standalone zero-AndroidX Android Views showcase for {@code nativeview-adaptive-paint-android}.
 *
 * Exercises live Android Light/Dark framework themes through {@link SystemPalette},
 * 4-word {@code nv.adaptive_paint} packing via {@code AdaptivePaintResolver.packRow}, and
 * 3-tier precedence resolution (SystemColor > explicit Light/Dark pair > fixed RGBA).
 */
class MainActivity : Activity() {
    internal val state = ShowcaseState()
    internal lateinit var palette: SystemPalette
        private set

    internal lateinit var scrollView: ScrollView
        private set
    internal lateinit var stageContainer: LinearLayout
        private set
    internal lateinit var previewCard: LinearLayout
        private set
    internal lateinit var previewTitle: TextView
        private set
    internal lateinit var previewBadge: TextView
        private set
    internal lateinit var previewDetail: TextView
        private set
    internal lateinit var previewWords: TextView
        private set

    internal val appearanceButtons = LinkedHashMap<AppearanceMode, Button>()
    internal val tierButtons = LinkedHashMap<ResolutionTier, Button>()
    internal val toneButtons = LinkedHashMap<Int, Button>()
    internal val swatchButtons = LinkedHashMap<Int, LinearLayout>()

    internal lateinit var cardBackground: GradientDrawable
        private set
    private lateinit var badgeBackground: GradientDrawable
    private val appearanceDrawables = LinkedHashMap<AppearanceMode, GradientDrawable>()
    private val tierDrawables = LinkedHashMap<ResolutionTier, GradientDrawable>()
    private val toneDrawables = LinkedHashMap<Int, GradientDrawable>()
    private val swatchDrawables = LinkedHashMap<Int, GradientDrawable>()

    private lateinit var headerTitle: TextView
    private lateinit var headerSubtitle: TextView
    private lateinit var swatchHeading: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        palette = SystemPalette(this)

        scrollView = ScrollView(this).apply {
            isFillViewport = true
        }
        stageContainer = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(16), dp(16), dp(24))
        }
        scrollView.addView(stageContainer)

        buildHeader()
        buildControls()
        buildPreviewCard()
        buildSwatchGallery()

        setContentView(scrollView)
        render()
    }

    private fun buildHeader() {
        headerTitle = TextView(this).apply {
            text = "NativeView Adaptive Paint — Android"
            textSize = 20f
            typeface = Typeface.DEFAULT_BOLD
        }
        headerSubtitle = TextView(this).apply {
            val densityLabel = if (AdaptivePaint.DENSE) "dense" else "sparse"
            text = "nv.adaptive_paint: ${AdaptivePaint.WORDS} words ($densityLabel) | " +
                "${ShowcaseState.ACTIVE_SYSTEM_ROLES.size} SystemColor roles | " +
                "${ShowcaseState.TONE_PRESETS.size} SemanticTone buckets"
            textSize = 12f
            typeface = Typeface.MONOSPACE
            setPadding(0, dp(4), 0, dp(12))
        }
        stageContainer.addView(headerTitle)
        stageContainer.addView(headerSubtitle)
    }

    private fun buildControls() {
        val appearanceRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, 0, 0, dp(10))
        }
        for (mode in AppearanceMode.entries) {
            val bg = makeRoundedDrawable(dp(8))
            appearanceDrawables[mode] = bg
            val btn = Button(this).apply {
                text = mode.label
                isAllCaps = false
                background = bg
                setPadding(dp(14), dp(8), dp(14), dp(8))
                setOnClickListener {
                    state.appearance = mode
                    render()
                }
            }
            val lp = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                if (mode != AppearanceMode.entries.first()) marginStart = dp(8)
            }
            appearanceRow.addView(btn, lp)
            appearanceButtons[mode] = btn
        }
        stageContainer.addView(appearanceRow)

        val tierRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, 0, 0, dp(10))
        }
        for (tier in ResolutionTier.entries) {
            val bg = makeRoundedDrawable(dp(8))
            tierDrawables[tier] = bg
            val btn = Button(this).apply {
                text = tier.label
                textSize = 11f
                isAllCaps = false
                background = bg
                setPadding(dp(8), dp(8), dp(8), dp(8))
                setOnClickListener {
                    state.tier = tier
                    render()
                }
            }
            val lp = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                if (tier != ResolutionTier.entries.first()) marginStart = dp(6)
            }
            tierRow.addView(btn, lp)
            tierButtons[tier] = btn
        }
        stageContainer.addView(tierRow)

        val toneRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, 0, 0, dp(14))
        }
        for (preset in ShowcaseState.TONE_PRESETS) {
            val bg = makeRoundedDrawable(dp(6))
            toneDrawables[preset.tone] = bg
            val btn = Button(this).apply {
                text = preset.label
                textSize = 10f
                isAllCaps = false
                background = bg
                setPadding(dp(4), dp(6), dp(4), dp(6))
                setOnClickListener {
                    state.selectedTone = preset.tone
                    if (state.tier == ResolutionTier.FixedRgbaTier) {
                        state.tier = ResolutionTier.ExplicitPairTier
                    }
                    render()
                }
            }
            val lp = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                if (preset != ShowcaseState.TONE_PRESETS.first()) marginStart = dp(4)
            }
            toneRow.addView(btn, lp)
            toneButtons[preset.tone] = btn
        }
        stageContainer.addView(toneRow)
    }

    private fun buildPreviewCard() {
        cardBackground = makeRoundedDrawable(dp(12))
        badgeBackground = makeRoundedDrawable(dp(6))

        previewCard = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = cardBackground
            setPadding(dp(16), dp(14), dp(16), dp(14))
        }

        val topRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        previewTitle = TextView(this).apply {
            text = "Live 3-Tier Precedence Card"
            textSize = 16f
            typeface = Typeface.DEFAULT_BOLD
        }
        previewBadge = TextView(this).apply {
            textSize = 11f
            typeface = Typeface.MONOSPACE
            background = badgeBackground
            setPadding(dp(8), dp(4), dp(8), dp(4))
        }
        topRow.addView(previewTitle, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        topRow.addView(previewBadge)

        previewDetail = TextView(this).apply {
            textSize = 12f
            typeface = Typeface.MONOSPACE
            setPadding(0, dp(8), 0, dp(4))
        }
        previewWords = TextView(this).apply {
            textSize = 11f
            typeface = Typeface.MONOSPACE
        }

        previewCard.addView(topRow)
        previewCard.addView(previewDetail)
        previewCard.addView(previewWords)

        val cardLp = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
        ).apply {
            bottomMargin = dp(16)
        }
        stageContainer.addView(previewCard, cardLp)
    }

    private fun buildSwatchGallery() {
        swatchHeading = TextView(this).apply {
            text = "Android Theme SystemColor Swatches (tap to apply in Tier 1)"
            textSize = 15f
            typeface = Typeface.DEFAULT_BOLD
            setPadding(0, 0, 0, dp(8))
        }
        stageContainer.addView(swatchHeading)

        val swatches = state.swatches(palette)
        var rowLayout: LinearLayout? = null
        swatches.forEachIndexed { idx, swatch ->
            if (idx % 2 == 0) {
                rowLayout = LinearLayout(this).apply {
                    orientation = LinearLayout.HORIZONTAL
                    setPadding(0, 0, 0, dp(8))
                }
                stageContainer.addView(rowLayout)
            }
            val tileBg = makeRoundedDrawable(dp(8))
            swatchDrawables[swatch.role] = tileBg
            val tile = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                background = tileBg
                setPadding(dp(10), dp(8), dp(10), dp(8))
                isClickable = true
                setOnClickListener {
                    state.selectSwatch(swatch.role)
                    render()
                }
            }

            val bars = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
            }
            val lightBar = View(this).apply {
                background = makeRoundedDrawable(dp(4)).apply {
                    setColor(Rgba.toArgb(swatch.lightRgba))
                }
            }
            val darkBar = View(this).apply {
                background = makeRoundedDrawable(dp(4)).apply {
                    setColor(Rgba.toArgb(swatch.darkRgba))
                }
            }
            val barLp1 = LinearLayout.LayoutParams(0, dp(20), 1f).apply { marginEnd = dp(4) }
            val barLp2 = LinearLayout.LayoutParams(0, dp(20), 1f)
            bars.addView(lightBar, barLp1)
            bars.addView(darkBar, barLp2)

            val nameTv = TextView(this).apply {
                text = swatch.label
                textSize = 12f
                typeface = Typeface.DEFAULT_BOLD
                setPadding(0, dp(6), 0, dp(2))
            }
            val hexTv = TextView(this).apply {
                text = "L ${ShowcaseState.formatHex(swatch.lightRgba)}  D ${ShowcaseState.formatHex(swatch.darkRgba)}"
                textSize = 10f
                typeface = Typeface.MONOSPACE
            }
            tile.addView(bars)
            tile.addView(nameTv)
            tile.addView(hexTv)

            val tileLp = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                if (idx % 2 == 1) marginStart = dp(8)
            }
            rowLayout?.addView(tile, tileLp)
            swatchButtons[swatch.role] = tile
        }
    }

    internal fun render() {
        val dark = state.appearance.isDark
        val canvasRgba = requireNotNull(palette.resolve(SystemColor.SURFACE_CANVAS, dark))
        val baseRgba = requireNotNull(palette.resolve(SystemColor.SURFACE_BASE, dark))
        val primaryLabelRgba = requireNotNull(palette.resolve(SystemColor.LABEL_PRIMARY, dark))
        val secondaryLabelRgba = requireNotNull(palette.resolve(SystemColor.LABEL_SECONDARY, dark))
        val borderSubtleRgba = requireNotNull(palette.resolve(SystemColor.BORDER_SUBTLE, dark))
        val accentRgba = requireNotNull(palette.resolve(SystemColor.ACCENT, dark))
        val onAccentRgba = requireNotNull(palette.resolve(SystemColor.ON_ACCENT, dark))

        val canvasArgb = Rgba.toArgb(canvasRgba)
        val baseArgb = Rgba.toArgb(baseRgba)
        val primaryLabelArgb = Rgba.toArgb(primaryLabelRgba)
        val secondaryLabelArgb = Rgba.toArgb(secondaryLabelRgba)
        val borderSubtleArgb = Rgba.toArgb(borderSubtleRgba)
        val accentArgb = Rgba.toArgb(accentRgba)
        val onAccentArgb = Rgba.toArgb(onAccentRgba)

        scrollView.setBackgroundColor(canvasArgb)
        stageContainer.setBackgroundColor(canvasArgb)
        headerTitle.setTextColor(primaryLabelArgb)
        headerSubtitle.setTextColor(secondaryLabelArgb)
        swatchHeading.setTextColor(primaryLabelArgb)

        for ((mode, btn) in appearanceButtons) {
            val active = state.appearance == mode
            val bg = requireNotNull(appearanceDrawables[mode])
            bg.setColor(if (active) accentArgb else baseArgb)
            bg.setStroke(dp(1), if (active) accentArgb else borderSubtleArgb)
            btn.setTextColor(if (active) onAccentArgb else primaryLabelArgb)
        }

        for ((tier, btn) in tierButtons) {
            val active = state.tier == tier
            val bg = requireNotNull(tierDrawables[tier])
            bg.setColor(if (active) accentArgb else baseArgb)
            bg.setStroke(dp(1), if (active) accentArgb else borderSubtleArgb)
            btn.setTextColor(if (active) onAccentArgb else primaryLabelArgb)
        }

        for (preset in ShowcaseState.TONE_PRESETS) {
            val active = state.selectedTone == preset.tone && state.tier != ResolutionTier.FixedRgbaTier
            val btn = requireNotNull(toneButtons[preset.tone])
            val bg = requireNotNull(toneDrawables[preset.tone])
            bg.setColor(if (active) accentArgb else baseArgb)
            bg.setStroke(dp(1), if (active) accentArgb else borderSubtleArgb)
            btn.setTextColor(if (active) onAccentArgb else primaryLabelArgb)
        }

        val resolved = state.resolve(palette)
        val cardBgArgb = Rgba.toArgb(resolved.bgRgba)
        val cardFgArgb = Rgba.toArgb(resolved.fgRgba)
        val cardBorderArgb = Rgba.toArgb(resolved.borderRgba)

        cardBackground.setColor(cardBgArgb)
        cardBackground.setStroke(dp(2), cardBorderArgb)
        badgeBackground.setColor(cardBorderArgb)

        previewTitle.setTextColor(cardFgArgb)
        previewBadge.text = resolved.tier.label
        previewBadge.setTextColor(
            if (Rgba.luma(resolved.borderRgba) >= 150) 0xFF0F172A.toInt() else 0xFFFFFFFF.toInt(),
        )
        val encodedTone = AdaptivePaintResolver.bgTone(resolved.rowWords)
        previewDetail.text =
            "bg=${ShowcaseState.formatHex(resolved.bgRgba)}  " +
            "fg=${ShowcaseState.formatHex(resolved.fgRgba)}  " +
            "border=${ShowcaseState.formatHex(resolved.borderRgba)}  " +
            "tone=${ShowcaseState.toneLabel(encodedTone)}"
        previewDetail.setTextColor(cardFgArgb)
        previewWords.text = "row words: ${resolved.hexWords}"
        previewWords.setTextColor(cardFgArgb)

        for ((role, tile) in swatchButtons) {
            val selected = state.tier == ResolutionTier.SystemColorTier &&
                (role == state.bgSystemRole || role == state.fgSystemRole || role == state.borderSystemRole)
            val tileBg = requireNotNull(swatchDrawables[role])
            tileBg.setColor(baseArgb)
            tileBg.setStroke(if (selected) dp(2) else dp(1), if (selected) accentArgb else borderSubtleArgb)
            (tile.getChildAt(1) as? TextView)?.setTextColor(primaryLabelArgb)
            (tile.getChildAt(2) as? TextView)?.setTextColor(secondaryLabelArgb)
        }
    }

    private fun makeRoundedDrawable(radiusPx: Int): GradientDrawable =
        GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            cornerRadius = radiusPx.toFloat()
        }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).roundToInt().coerceAtLeast(1)
}
