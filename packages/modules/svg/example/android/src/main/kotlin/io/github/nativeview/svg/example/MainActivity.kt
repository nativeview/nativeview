package io.github.nativeview.svg.example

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
 * Standalone Android Views showcase exercising [io.github.nativeview.modules.svg.NvSvgAndroidComponent]
 * inside [io.github.nativeview.android.NvSceneRenderer] across all 4 SVG scenes, 4 `currentColor`
 * tint modes (including inherited `Typography.color`), RTL + `mirror_directional`, zoom, and fit modes.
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
    private val tintButtons = LinkedHashMap<ShowcaseTint, Button>()
    private val zoomButtons = LinkedHashMap<ShowcaseZoom, Button>()
    private val fitButtons = LinkedHashMap<ShowcaseFitMode, Button>()
    private lateinit var rtlButton: Button
    private lateinit var mirrorButton: Button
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
                tint = ShowcaseTint.fromOrdinal(state.getInt(KEY_TINT, 0)),
                isRtl = state.getBoolean(KEY_RTL, false),
                mirrorDirectional = state.getBoolean(KEY_MIRROR, false),
                zoom = ShowcaseZoom.fromOrdinal(state.getInt(KEY_ZOOM, 1)),
                fitMode = ShowcaseFitMode.fromOrdinal(state.getInt(KEY_FIT, 0)),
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
        outState.putInt(KEY_TINT, config.tint.ordinal)
        outState.putBoolean(KEY_RTL, config.isRtl)
        outState.putBoolean(KEY_MIRROR, config.mirrorDirectional)
        outState.putInt(KEY_ZOOM, config.zoom.ordinal)
        outState.putInt(KEY_FIT, config.fitMode.ordinal)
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
        for ((tint, button) in tintButtons) {
            styleButton(button, tint == config.tint)
        }
        for ((zoom, button) in zoomButtons) {
            styleButton(button, zoom == config.zoom)
        }
        for ((fit, button) in fitButtons) {
            styleButton(button, fit == config.fitMode)
        }
        rtlButton.text = if (config.isRtl) "Direction: RTL" else "Direction: LTR"
        styleButton(rtlButton, config.isRtl)

        mirrorButton.text = if (config.mirrorDirectional) "Mirror: ON" else "Mirror: OFF"
        styleButton(mirrorButton, config.mirrorDirectional)

        val m = stageHost.lastMetrics
        val r = stageHost.lastSvgRect
        statusText.text = String.format(
            Locale.US,
            "Scene: %s | Tint: %s | %s | Mirror: %s | Fit: %s (%.0fx%.0f) | Shapes: %d (%dB)",
            config.scene.label,
            config.tint.label,
            if (config.isRtl) "RTL" else "LTR",
            if (config.mirrorDirectional) "ON" else "OFF",
            config.fitMode.label,
            r.width,
            r.height,
            m.shapeCount,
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
                text = "NativeView SVG Showcase"
                textSize = 20f
                setTextColor(theme.primaryText)
                setTypeface(null, Typeface.BOLD)
            },
        )
        column.addView(
            TextView(this).apply {
                text = "NvSvgAndroidComponent + NvSceneRenderer (nv.res.svg_picture, currentColor, RTL mirror)"
                textSize = 12f
                setTextColor(theme.secondaryText)
                setPadding(0, dp(4), 0, dp(12))
            },
        )

        val stageCard = makeCard("Live SVG Stage")
        stageFrame = FrameLayout(this).apply {
            tag = TAG_STAGE
            setBackgroundColor(Color.parseColor("#0B1120"))
            addOnLayoutChangeListener { _, l, t, r, b, ol, ot, or, ob ->
                if (::stageHost.isInitialized && !stageHost.isDisposed && (r - l != or - ol || b - t != ob - ot)) {
                    stageFrame.removeCallbacks(pendingResizeRunnable)
                    stageFrame.post(pendingResizeRunnable)
                }
            }
        }
        stageCard.addView(
            stageFrame,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(180)),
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
                        updateConfig(config.selectScene(scene))
                    }.also { sceneButtons[scene] = it }
                },
            ),
        )
        sceneCard.addView(
            makeButtonRow(
                ShowcaseScene.entries.drop(2).map { scene ->
                    makeControlButton(scene.label, scene.tag) {
                        updateConfig(config.selectScene(scene))
                    }.also { sceneButtons[scene] = it }
                },
            ),
        )
        column.addView(sceneCard)

        val tintCard = makeCard("currentColor Tint & RTL Mirroring")
        tintCard.addView(
            makeButtonRow(
                ShowcaseTint.entries.map { tint ->
                    makeControlButton(tint.label, tint.tag) {
                        updateConfig(config.copy(tint = tint))
                    }.also { tintButtons[tint] = it }
                },
            ),
        )
        rtlButton = makeControlButton("Direction: LTR", TAG_BTN_RTL) {
            updateConfig(config.toggleRtl())
        }
        mirrorButton = makeControlButton("Mirror: OFF", TAG_BTN_MIRROR) {
            updateConfig(config.toggleMirrorDirectional())
        }
        tintCard.addView(makeButtonRow(listOf(rtlButton, mirrorButton)))
        column.addView(tintCard)

        val fitCard = makeCard("Container Fit & ViewBox Zoom")
        fitCard.addView(
            makeButtonRow(
                ShowcaseFitMode.entries.map { fit ->
                    makeControlButton(fit.label, fit.tag) {
                        updateConfig(config.copy(fitMode = fit))
                    }.also { fitButtons[fit] = it }
                },
            ),
        )
        fitCard.addView(
            makeButtonRow(
                ShowcaseZoom.entries.map { zoom ->
                    makeControlButton(zoom.label, zoom.tag) {
                        updateConfig(config.copy(zoom = zoom))
                    }.also { zoomButtons[zoom] = it }
                },
            ),
        )
        column.addView(fitCard)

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
        const val TAG_ROOT = "svg_showcase_root"
        const val TAG_STAGE = "svg_stage"
        const val TAG_STATUS = "svg_status"
        const val TAG_SUBTITLE = "svg_subtitle"
        const val TAG_BTN_RTL = "btn_toggle_rtl"
        const val TAG_BTN_MIRROR = "btn_toggle_mirror"

        private const val KEY_SCENE = "svg.scene"
        private const val KEY_TINT = "svg.tint"
        private const val KEY_RTL = "svg.rtl"
        private const val KEY_MIRROR = "svg.mirror"
        private const val KEY_ZOOM = "svg.zoom"
        private const val KEY_FIT = "svg.fit"
    }
}
