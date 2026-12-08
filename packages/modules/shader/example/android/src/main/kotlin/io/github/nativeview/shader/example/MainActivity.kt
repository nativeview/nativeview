package io.github.nativeview.shader.example

import android.app.Activity
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import java.util.Locale

private data class UiTheme(
    val rootBg: Int,
    val cardBg: Int,
    val cardBorder: Int,
    val primaryText: Int,
    val secondaryText: Int,
    val buttonBg: Int,
    val buttonSelectedBg: Int,
    val buttonText: Int,
    val buttonSelectedText: Int,
) {
    companion object {
        val Light = UiTheme(
            rootBg = Color.parseColor("#F5F7FB"),
            cardBg = Color.parseColor("#FFFFFF"),
            cardBorder = Color.parseColor("#D6DCE8"),
            primaryText = Color.parseColor("#111827"),
            secondaryText = Color.parseColor("#4B5563"),
            buttonBg = Color.parseColor("#E2E8F0"),
            buttonSelectedBg = Color.parseColor("#0284C7"),
            buttonText = Color.parseColor("#0F172A"),
            buttonSelectedText = Color.parseColor("#FFFFFF"),
        )
        val Dark = UiTheme(
            rootBg = Color.parseColor("#0F172A"),
            cardBg = Color.parseColor("#1E293B"),
            cardBorder = Color.parseColor("#334155"),
            primaryText = Color.parseColor("#F8FAFC"),
            secondaryText = Color.parseColor("#CBD5E1"),
            buttonBg = Color.parseColor("#334155"),
            buttonSelectedBg = Color.parseColor("#38BDF8"),
            buttonText = Color.parseColor("#F8FAFC"),
            buttonSelectedText = Color.parseColor("#0F172A"),
        )
    }
}

/**
 * Standalone Android Views showcase exercising [io.github.nativeview.modules.shader.NvShaderAndroidComponent]
 * inside [io.github.nativeview.android.NvSceneRenderer] across all 5 presets, 3 curated palettes,
 * time stepping, live animate/pause controls, and continuous rounded clipping.
 */
class MainActivity : Activity() {
    var config: ShowcaseConfig = ShowcaseConfig()
        private set

    lateinit var stageHost: StageHost
        private set

    private lateinit var theme: UiTheme
    private lateinit var stageFrame: FrameLayout
    private lateinit var statusText: TextView
    private lateinit var uniformsText: TextView
    private val presetButtons = LinkedHashMap<ShowcasePreset, Button>()
    private val paletteButtons = LinkedHashMap<ShowcasePalette, Button>()
    private lateinit var animateButton: Button
    private lateinit var pauseButton: Button
    private lateinit var clipButton: Button
    private lateinit var curveButton: Button
    private var isStarted = false
    private val pendingResizeRunnable = Runnable {
        if (isStarted && !isDestroyed && !isFinishing && ::stageHost.isInitialized && !stageHost.isDisposed) {
            applyConfig()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val isDark = (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
            Configuration.UI_MODE_NIGHT_YES
        theme = if (isDark) UiTheme.Dark else UiTheme.Light

        savedInstanceState?.let { state ->
            config = ShowcaseConfig(
                preset = ShowcasePreset.fromOrdinal(state.getInt(KEY_PRESET, 0)),
                palette = ShowcasePalette.fromOrdinal(state.getInt(KEY_PALETTE, 0)),
                timeS = state.getFloat(KEY_TIME_S, 0.75f),
                animate = state.getBoolean(KEY_ANIMATE, false),
                paused = state.getBoolean(KEY_PAUSED, false),
                clipToBounds = state.getBoolean(KEY_CLIP, true),
                cornerCurve = ShowcaseCornerCurve.fromOrdinal(state.getInt(KEY_CURVE, 1)),
            )
        }

        setContentView(buildUi())
        val density = resources.displayMetrics.density.takeIf { it.isFinite() && it > 0f } ?: 1f
        stageHost = StageHost(this, stageFrame, density)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putInt(KEY_PRESET, config.preset.ordinal)
        outState.putInt(KEY_PALETTE, config.palette.ordinal)
        outState.putFloat(KEY_TIME_S, config.sanitizedTimeS)
        outState.putBoolean(KEY_ANIMATE, config.animate)
        outState.putBoolean(KEY_PAUSED, config.paused)
        outState.putBoolean(KEY_CLIP, config.clipToBounds)
        outState.putInt(KEY_CURVE, config.cornerCurve.ordinal)
    }

    override fun onStart() {
        super.onStart()
        isStarted = true
        if (::stageHost.isInitialized && !stageHost.isDisposed) {
            applyConfig()
        }
    }

    override fun onStop() {
        isStarted = false
        if (::stageFrame.isInitialized) {
            stageFrame.removeCallbacks(pendingResizeRunnable)
        }
        if (::stageHost.isInitialized && !stageHost.isDisposed && config.isRunning) {
            stageHost.apply(config.copy(paused = true))
        }
        super.onStop()
    }

    override fun onDestroy() {
        if (::stageFrame.isInitialized) {
            stageFrame.removeCallbacks(pendingResizeRunnable)
        }
        if (::stageHost.isInitialized) {
            stageHost.dispose()
        }
        super.onDestroy()
    }

    private fun updateConfig(next: ShowcaseConfig) {
        config = next
        applyConfig()
    }

    private fun applyConfig() {
        val density = resources.displayMetrics.density.takeIf { it.isFinite() && it > 0f } ?: 1f
        val widthDp = if (stageFrame.width > 0) stageFrame.width / density else StageHost.DEFAULT_STAGE_WIDTH_DP
        val heightDp = if (stageFrame.height > 0) stageFrame.height / density else StageHost.DEFAULT_STAGE_HEIGHT_DP
        val effectiveConfig = if (!isStarted && config.isRunning) config.copy(paused = true) else config
        stageHost.apply(effectiveConfig, widthDp, heightDp)
        refreshUi()
    }

    private fun refreshUi() {
        for ((preset, button) in presetButtons) {
            styleButton(button, preset == config.preset)
        }
        for ((palette, button) in paletteButtons) {
            styleButton(button, palette == config.palette)
        }
        animateButton.text = if (config.animate) "Animate: ON" else "Animate: OFF"
        styleButton(animateButton, config.animate)

        pauseButton.text = if (config.paused) "Paused: YES" else "Paused: NO"
        styleButton(pauseButton, config.paused)

        clipButton.text = if (config.clipToBounds) "Clip: ON" else "Clip: OFF"
        styleButton(clipButton, config.clipToBounds)

        curveButton.text = "Corners: ${config.cornerCurve.label}"
        styleButton(curveButton, config.cornerCurve == ShowcaseCornerCurve.Continuous)

        val apiMode = if (stageFrame.isHardwareAccelerated && Build.VERSION.SDK_INT >= 33) {
            "RuntimeShader (API ${Build.VERSION.SDK_INT})"
        } else {
            "CPU fallback (API ${Build.VERSION.SDK_INT})"
        }
        val cache = stageHost.runtimeCache
        statusText.text = String.format(
            Locale.US,
            "Preset: %s | Palette: %s | iTime: %.2fs | Running: %s | Mode: %s | Cache: shaders=%d bitmaps=%d",
            config.preset.fullName,
            config.palette.label,
            config.sanitizedTimeS,
            config.isRunning,
            apiMode,
            cache.shaderCacheSize(),
            cache.bitmapCacheSize(),
        )
        uniformsText.text = config.formatUniformReadout(stageHost.lastUniformBytes())
    }

    private fun buildUi(): View {
        val scroll = ScrollView(this).apply {
            tag = TAG_ROOT
            setBackgroundColor(theme.rootBg)
        }
        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val pad = dp(16)
            setPadding(pad, pad, pad, pad)
        }
        scroll.addView(
            column,
            ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
        )

        column.addView(
            TextView(this).apply {
                text = "NativeView Shader Showcase"
                textSize = 20f
                setTextColor(theme.primaryText)
                setTypeface(null, Typeface.BOLD)
            },
        )
        column.addView(
            TextView(this).apply {
                text = "NvShaderAndroidComponent + NvSceneRenderer (AGSL RuntimeShader / CPU fallback)"
                textSize = 12f
                setTextColor(theme.secondaryText)
                setPadding(0, dp(4), 0, dp(12))
            },
        )

        // Stage card
        val stageCard = makeCard("Live Shader Stage")
        stageFrame = FrameLayout(this).apply {
            tag = TAG_STAGE
            setBackgroundColor(Color.parseColor("#0B1120"))
            addOnAttachStateChangeListener(
                object : View.OnAttachStateChangeListener {
                    override fun onViewAttachedToWindow(v: View) {
                        if (isStarted && ::stageHost.isInitialized && !stageHost.isDisposed) {
                            refreshUi()
                        }
                    }

                    override fun onViewDetachedFromWindow(v: View) = Unit
                },
            )
            addOnLayoutChangeListener { _, l, t, r, b, ol, ot, or, ob ->
                if (isStarted && ::stageHost.isInitialized && !stageHost.isDisposed && (r - l != or - ol || b - t != ob - ot)) {
                    stageFrame.removeCallbacks(pendingResizeRunnable)
                    stageFrame.post(pendingResizeRunnable)
                }
            }
        }
        stageCard.addView(
            stageFrame,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(200)),
        )
        statusText = TextView(this).apply {
            tag = TAG_STATUS
            textSize = 12f
            typeface = Typeface.MONOSPACE
            setTextColor(theme.primaryText)
            setPadding(0, dp(8), 0, dp(4))
        }
        uniformsText = TextView(this).apply {
            tag = TAG_UNIFORMS
            textSize = 11f
            typeface = Typeface.MONOSPACE
            setTextColor(theme.secondaryText)
        }
        stageCard.addView(statusText)
        stageCard.addView(uniformsText)
        column.addView(stageCard)

        // Presets card
        val presetCard = makeCard("Presets")
        presetCard.addView(
            makeButtonRow(
                ShowcasePreset.entries.take(3).map { preset ->
                    makeControlButton(preset.label, preset.tag) {
                        updateConfig(config.copy(preset = preset))
                    }.also { presetButtons[preset] = it }
                },
            ),
        )
        presetCard.addView(
            makeButtonRow(
                ShowcasePreset.entries.drop(3).map { preset ->
                    makeControlButton(preset.label, preset.tag) {
                        updateConfig(config.copy(preset = preset))
                    }.also { presetButtons[preset] = it }
                },
            ),
        )
        column.addView(presetCard)

        // Palettes card
        val paletteCard = makeCard("Uniform Palettes")
        paletteCard.addView(
            makeButtonRow(
                ShowcasePalette.entries.map { palette ->
                    makeControlButton(palette.label, palette.tag) {
                        updateConfig(config.copy(palette = palette))
                    }.also { paletteButtons[palette] = it }
                },
            ),
        )
        column.addView(paletteCard)

        // Time & playback controls card
        val timeCard = makeCard("Time, Playback & Clip")
        val stepBtn = makeControlButton("+0.25s", TAG_BTN_STEP_TIME) {
            updateConfig(config.stepTime(0.25f))
        }
        val resetBtn = makeControlButton("Reset 0.00s", TAG_BTN_RESET_TIME) {
            updateConfig(config.resetTime())
        }
        animateButton = makeControlButton("Animate", TAG_BTN_ANIMATE) {
            updateConfig(config.toggleAnimate())
        }
        pauseButton = makeControlButton("Pause", TAG_BTN_PAUSE) {
            updateConfig(config.togglePause())
        }
        clipButton = makeControlButton("Clip", TAG_BTN_CLIP) {
            updateConfig(config.toggleClip())
        }
        curveButton = makeControlButton("Corners", TAG_BTN_CURVE) {
            updateConfig(config.toggleCornerCurve())
        }
        timeCard.addView(makeButtonRow(listOf(stepBtn, resetBtn)))
        timeCard.addView(makeButtonRow(listOf(animateButton, pauseButton)))
        timeCard.addView(makeButtonRow(listOf(clipButton, curveButton)))
        column.addView(timeCard)

        return scroll
    }

    private fun makeCard(title: String): LinearLayout {
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val pad = dp(12)
            setPadding(pad, pad, pad, pad)
            background = GradientDrawable().apply {
                setColor(theme.cardBg)
                setStroke(dp(1), theme.cardBorder)
                cornerRadius = dp(10).toFloat()
            }
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply { bottomMargin = dp(12) }
        }
        card.addView(
            TextView(this).apply {
                text = title
                textSize = 14f
                setTypeface(null, Typeface.BOLD)
                setTextColor(theme.primaryText)
                setPadding(0, 0, 0, dp(8))
            },
        )
        return card
    }

    private fun makeButtonRow(buttons: List<Button>): LinearLayout {
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply { bottomMargin = dp(6) }
        }
        for ((index, btn) in buttons.withIndex()) {
            row.addView(
                btn,
                LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                    if (index > 0) marginStart = dp(6)
                },
            )
        }
        return row
    }

    private fun makeControlButton(label: String, viewTag: String, onClick: () -> Unit): Button =
        Button(this).apply {
            text = label
            tag = viewTag
            isAllCaps = false
            textSize = 12f
            styleButton(this, selected = false)
            setOnClickListener { onClick() }
        }

    private fun styleButton(button: Button, selected: Boolean) {
        button.setTextColor(if (selected) theme.buttonSelectedText else theme.buttonText)
        button.background = GradientDrawable().apply {
            setColor(if (selected) theme.buttonSelectedBg else theme.buttonBg)
            cornerRadius = dp(8).toFloat()
        }
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt().coerceAtLeast(1)

    companion object {
        const val TAG_ROOT = "shader_showcase_root"
        const val TAG_STAGE = "shader_stage"
        const val TAG_STATUS = "shader_status"
        const val TAG_UNIFORMS = "shader_uniforms"
        const val TAG_BTN_STEP_TIME = "btn_step_time"
        const val TAG_BTN_RESET_TIME = "btn_reset_time"
        const val TAG_BTN_ANIMATE = "btn_toggle_animate"
        const val TAG_BTN_PAUSE = "btn_toggle_pause"
        const val TAG_BTN_CLIP = "btn_toggle_clip"
        const val TAG_BTN_CURVE = "btn_toggle_curve"

        private const val KEY_PRESET = "shader.preset"
        private const val KEY_PALETTE = "shader.palette"
        private const val KEY_TIME_S = "shader.time_s"
        private const val KEY_ANIMATE = "shader.animate"
        private const val KEY_PAUSED = "shader.paused"
        private const val KEY_CLIP = "shader.clip"
        private const val KEY_CURVE = "shader.curve"
    }
}
