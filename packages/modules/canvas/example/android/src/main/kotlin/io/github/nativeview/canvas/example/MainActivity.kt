package io.github.nativeview.canvas.example

import android.app.Activity
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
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
 * Standalone Android Views showcase exercising [io.github.nativeview.modules.canvas.NvCanvasAndroidComponent]
 * inside [io.github.nativeview.android.NvSceneRenderer] across all 4 draw-list scenes, 3 palettes,
 * zoom levels, clip masks, and generation-bumped frame steps.
 */
class MainActivity : Activity() {
    var config: ShowcaseConfig = ShowcaseConfig()
        private set

    lateinit var stageHost: StageHost
        private set

    private lateinit var theme: UiTheme
    private lateinit var stageFrame: FrameLayout
    private lateinit var statusText: TextView
    private lateinit var subtitleText: TextView
    private val sceneButtons = LinkedHashMap<ShowcaseScene, Button>()
    private val paletteButtons = LinkedHashMap<ShowcasePalette, Button>()
    private val zoomButtons = LinkedHashMap<ShowcaseZoom, Button>()
    private lateinit var clipButton: Button
    private val pendingResizeRunnable = Runnable {
        if (!isDestroyed && !isFinishing && ::stageHost.isInitialized && !stageHost.isDisposed) {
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
                scene = ShowcaseScene.fromOrdinal(state.getInt(KEY_SCENE, 0)),
                palette = ShowcasePalette.fromOrdinal(state.getInt(KEY_PALETTE, 0)),
                clipEnabled = state.getBoolean(KEY_CLIP, false),
                zoom = ShowcaseZoom.fromOrdinal(state.getInt(KEY_ZOOM, 1)),
                phaseStep = state.getInt(KEY_PHASE, 0),
            )
        }

        setContentView(buildUi())
        val density = resources.displayMetrics.density.takeIf { it.isFinite() && it > 0f } ?: 1f
        stageHost = StageHost(this, stageFrame, density)
        applyConfig()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putInt(KEY_SCENE, config.scene.ordinal)
        outState.putInt(KEY_PALETTE, config.palette.ordinal)
        outState.putBoolean(KEY_CLIP, config.clipEnabled)
        outState.putInt(KEY_ZOOM, config.zoom.ordinal)
        outState.putInt(KEY_PHASE, config.phaseStep)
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
        stageHost.apply(config, widthDp, heightDp)
        refreshUi()
    }

    private fun refreshUi() {
        for ((scene, button) in sceneButtons) {
            styleButton(button, scene == config.scene)
        }
        for ((palette, button) in paletteButtons) {
            styleButton(button, palette == config.palette)
        }
        for ((zoom, button) in zoomButtons) {
            styleButton(button, zoom == config.zoom)
        }
        clipButton.text = if (config.clipEnabled) "Clip Mask: ON" else "Clip Mask: OFF"
        styleButton(clipButton, config.clipEnabled)

        val m = stageHost.lastMetrics
        statusText.text = String.format(
            Locale.US,
            "Scene: %s | Palette: %s | Zoom: %s | Phase: %d | Gen: %d | Ops: %d (%dB)",
            config.scene.label,
            config.palette.label,
            config.zoom.label,
            config.phaseStep,
            stageHost.generation,
            m.opCount,
            m.byteCount,
        )
        subtitleText.text = config.scene.subtitle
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
                text = "NativeView Canvas Showcase"
                textSize = 20f
                setTextColor(theme.primaryText)
                setTypeface(null, Typeface.BOLD)
            },
        )
        column.addView(
            TextView(this).apply {
                text = "NvCanvasAndroidComponent + NvSceneRenderer (flat nv.res.draw_list streaming)"
                textSize = 12f
                setTextColor(theme.secondaryText)
                setPadding(0, dp(4), 0, dp(12))
            },
        )

        val stageCard = makeCard("Live Canvas Stage")
        stageFrame = FrameLayout(this).apply {
            tag = TAG_STAGE
            setBackgroundColor(Color.parseColor("#0D1524"))
            addOnLayoutChangeListener { _, l, t, r, b, ol, ot, or, ob ->
                if (::stageHost.isInitialized && !stageHost.isDisposed && (r - l != or - ol || b - t != ob - ot)) {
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
        subtitleText = TextView(this).apply {
            tag = TAG_SUBTITLE
            textSize = 11f
            setTextColor(theme.secondaryText)
        }
        stageCard.addView(statusText)
        stageCard.addView(subtitleText)
        column.addView(stageCard)

        val sceneCard = makeCard("Scenes")
        sceneCard.addView(
            makeButtonRow(
                ShowcaseScene.entries.take(2).map { scene ->
                    makeControlButton(scene.label, scene.tag) {
                        updateConfig(config.copy(scene = scene))
                    }.also { sceneButtons[scene] = it }
                },
            ),
        )
        sceneCard.addView(
            makeButtonRow(
                ShowcaseScene.entries.drop(2).map { scene ->
                    makeControlButton(scene.label, scene.tag) {
                        updateConfig(config.copy(scene = scene))
                    }.also { sceneButtons[scene] = it }
                },
            ),
        )
        column.addView(sceneCard)

        val paletteCard = makeCard("Palettes & Zoom")
        paletteCard.addView(
            makeButtonRow(
                ShowcasePalette.entries.map { palette ->
                    makeControlButton(palette.label, palette.tag) {
                        updateConfig(config.copy(palette = palette))
                    }.also { paletteButtons[palette] = it }
                },
            ),
        )
        paletteCard.addView(
            makeButtonRow(
                ShowcaseZoom.entries.map { zoom ->
                    makeControlButton(zoom.label, zoom.tag) {
                        updateConfig(config.copy(zoom = zoom))
                    }.also { zoomButtons[zoom] = it }
                },
            ),
        )
        column.addView(paletteCard)

        val actionCard = makeCard("Clip & Frame Controls")
        clipButton = makeControlButton("Clip Mask", TAG_BTN_CLIP) {
            updateConfig(config.toggleClip())
        }
        val stepBtn = makeControlButton("Step Frame (+1)", TAG_BTN_STEP_FRAME) {
            updateConfig(config.stepFrame())
        }
        val resetBtn = makeControlButton("Reset Phase", TAG_BTN_RESET) {
            updateConfig(config.resetPhase())
        }
        actionCard.addView(makeButtonRow(listOf(clipButton, stepBtn, resetBtn)))
        column.addView(actionCard)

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
        const val TAG_ROOT = "canvas_showcase_root"
        const val TAG_STAGE = "canvas_stage"
        const val TAG_STATUS = "canvas_status"
        const val TAG_SUBTITLE = "canvas_subtitle"
        const val TAG_BTN_CLIP = "btn_toggle_clip"
        const val TAG_BTN_STEP_FRAME = "btn_step_frame"
        const val TAG_BTN_RESET = "btn_reset_phase"

        private const val KEY_SCENE = "canvas.scene"
        private const val KEY_PALETTE = "canvas.palette"
        private const val KEY_CLIP = "canvas.clip"
        private const val KEY_ZOOM = "canvas.zoom"
        private const val KEY_PHASE = "canvas.phase"
    }
}
