package io.github.nativeview.shader.example

import android.app.Activity
import android.graphics.Color
import android.graphics.Typeface
import android.os.Build
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import io.github.nativeview.showcase.ShowcaseViews
import io.github.nativeview.showcase.StageFrame
import java.util.Locale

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

    private lateinit var ui: ShowcaseViews
    private lateinit var stageFrame: StageFrame
    private lateinit var statusText: TextView
    private lateinit var uniformsText: TextView
    private val presetButtons = LinkedHashMap<ShowcasePreset, Button>()
    private val paletteButtons = LinkedHashMap<ShowcasePalette, Button>()
    private lateinit var animateButton: Button
    private lateinit var pauseButton: Button
    private lateinit var clipButton: Button
    private lateinit var curveButton: Button
    private var isStarted = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = ShowcaseViews(this)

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
        stageHost = StageHost(this, stageFrame, ui.density)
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
        if (::stageHost.isInitialized && !stageHost.isDisposed && config.isRunning) {
            stageHost.apply(config.copy(paused = true))
        }
        super.onStop()
    }

    override fun onDestroy() {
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
        val effectiveConfig = if (!isStarted && config.isRunning) config.copy(paused = true) else config
        stageHost.apply(effectiveConfig, stageFrame.widthDp, stageFrame.heightDp)
        refreshUi()
    }

    private fun refreshUi() {
        for ((preset, button) in presetButtons) {
            ui.styleToggle(button, preset == config.preset)
        }
        for ((palette, button) in paletteButtons) {
            ui.styleToggle(button, palette == config.palette)
        }
        animateButton.text = if (config.animate) "Animate: ON" else "Animate: OFF"
        ui.styleToggle(animateButton, config.animate)

        pauseButton.text = if (config.paused) "Paused: YES" else "Paused: NO"
        ui.styleToggle(pauseButton, config.paused)

        clipButton.text = if (config.clipToBounds) "Clip: ON" else "Clip: OFF"
        ui.styleToggle(clipButton, config.clipToBounds)

        curveButton.text = "Corners: ${config.cornerCurve.label}"
        ui.styleToggle(curveButton, config.cornerCurve == ShowcaseCornerCurve.Continuous)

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
        val page = ui.page(
            TAG_ROOT,
            "NativeView Shader Showcase",
            "NvShaderAndroidComponent + NvSceneRenderer (AGSL RuntimeShader / CPU fallback)",
        )
        val column = page.column

        // Stage card
        val stageCard = ui.card("Live Shader Stage")
        stageFrame = StageFrame(this, StageHost.DEFAULT_STAGE_WIDTH_DP, StageHost.DEFAULT_STAGE_HEIGHT_DP) {
            if (isStarted && ::stageHost.isInitialized && !stageHost.isDisposed) applyConfig()
        }.apply {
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
        }
        stageCard.addView(
            stageFrame,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ui.dp(200)),
        )
        statusText = ui.statusText(TAG_STATUS)
        uniformsText = TextView(this).apply {
            tag = TAG_UNIFORMS
            textSize = 11f
            typeface = Typeface.MONOSPACE
            setTextColor(ui.theme.secondaryText)
        }
        stageCard.addView(statusText)
        stageCard.addView(uniformsText)
        column.addView(stageCard)

        // Presets card
        val presetCard = ui.card("Presets")
        presetCard.addView(
            ui.buttonRow(
                ShowcasePreset.entries.take(3).map { preset ->
                    ui.toggleButton(preset.label, preset.tag) {
                        updateConfig(config.copy(preset = preset))
                    }.also { presetButtons[preset] = it }
                },
            ),
        )
        presetCard.addView(
            ui.buttonRow(
                ShowcasePreset.entries.drop(3).map { preset ->
                    ui.toggleButton(preset.label, preset.tag) {
                        updateConfig(config.copy(preset = preset))
                    }.also { presetButtons[preset] = it }
                },
            ),
        )
        column.addView(presetCard)

        // Palettes card
        val paletteCard = ui.card("Uniform Palettes")
        paletteCard.addView(
            ui.buttonRow(
                ShowcasePalette.entries.map { palette ->
                    ui.toggleButton(palette.label, palette.tag) {
                        updateConfig(config.copy(palette = palette))
                    }.also { paletteButtons[palette] = it }
                },
            ),
        )
        column.addView(paletteCard)

        // Time & playback controls card
        val timeCard = ui.card("Time, Playback & Clip")
        val stepBtn = ui.toggleButton("+0.25s", TAG_BTN_STEP_TIME) {
            updateConfig(config.stepTime(0.25f))
        }
        val resetBtn = ui.toggleButton("Reset 0.00s", TAG_BTN_RESET_TIME) {
            updateConfig(config.resetTime())
        }
        animateButton = ui.toggleButton("Animate", TAG_BTN_ANIMATE) {
            updateConfig(config.toggleAnimate())
        }
        pauseButton = ui.toggleButton("Pause", TAG_BTN_PAUSE) {
            updateConfig(config.togglePause())
        }
        clipButton = ui.toggleButton("Clip", TAG_BTN_CLIP) {
            updateConfig(config.toggleClip())
        }
        curveButton = ui.toggleButton("Corners", TAG_BTN_CURVE) {
            updateConfig(config.toggleCornerCurve())
        }
        timeCard.addView(ui.buttonRow(listOf(stepBtn, resetBtn)))
        timeCard.addView(ui.buttonRow(listOf(animateButton, pauseButton)))
        timeCard.addView(ui.buttonRow(listOf(clipButton, curveButton)))
        column.addView(timeCard)

        return page.root
    }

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
