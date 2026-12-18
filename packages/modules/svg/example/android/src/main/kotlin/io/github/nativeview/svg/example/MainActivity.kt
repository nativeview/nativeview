package io.github.nativeview.svg.example

import android.app.Activity
import android.graphics.Color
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
 * Standalone Android Views showcase exercising [io.github.nativeview.modules.svg.NvSvgAndroidComponent]
 * inside [io.github.nativeview.android.NvSceneRenderer] across all 4 SVG scenes, 4 `currentColor`
 * tint modes (including inherited `Typography.color`), RTL + `mirror_directional`, zoom, and fit modes.
 */
class MainActivity : Activity() {
    var config: ShowcaseConfig = ShowcaseConfig()
        private set

    lateinit var stageHost: StageHost
        private set

    private lateinit var ui: ShowcaseViews
    private lateinit var stageFrame: StageFrame
    private lateinit var statusText: TextView
    private lateinit var subtitleText: TextView
    private val sceneButtons = LinkedHashMap<ShowcaseScene, Button>()
    private val tintButtons = LinkedHashMap<ShowcaseTint, Button>()
    private val zoomButtons = LinkedHashMap<ShowcaseZoom, Button>()
    private val fitButtons = LinkedHashMap<ShowcaseFitMode, Button>()
    private lateinit var rtlButton: Button
    private lateinit var mirrorButton: Button

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = ShowcaseViews(this)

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
        stageHost = StageHost(this, stageFrame, ui.density)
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
        stageHost.apply(config, stageFrame.widthDp, stageFrame.heightDp)
        refreshUi()
    }

    private fun refreshUi() {
        for ((scene, button) in sceneButtons) {
            ui.styleToggle(button, scene == config.scene)
        }
        for ((tint, button) in tintButtons) {
            ui.styleToggle(button, tint == config.tint)
        }
        for ((zoom, button) in zoomButtons) {
            ui.styleToggle(button, zoom == config.zoom)
        }
        for ((fit, button) in fitButtons) {
            ui.styleToggle(button, fit == config.fitMode)
        }
        rtlButton.text = if (config.isRtl) "Direction: RTL" else "Direction: LTR"
        ui.styleToggle(rtlButton, config.isRtl)

        mirrorButton.text = if (config.mirrorDirectional) "Mirror: ON" else "Mirror: OFF"
        ui.styleToggle(mirrorButton, config.mirrorDirectional)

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
        val page = ui.page(
            TAG_ROOT,
            "NativeView SVG Showcase",
            "NvSvgAndroidComponent + NvSceneRenderer (nv.res.svg_picture, currentColor, RTL mirror)",
        )
        val column = page.column

        val stageCard = ui.card("Live SVG Stage")
        stageFrame = StageFrame(this, StageHost.DEFAULT_STAGE_WIDTH_DP, StageHost.DEFAULT_STAGE_HEIGHT_DP) {
            if (::stageHost.isInitialized && !stageHost.isDisposed) applyConfig()
        }.apply {
            tag = TAG_STAGE
            setBackgroundColor(Color.parseColor("#0B1120"))
        }
        stageCard.addView(
            stageFrame,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ui.dp(180)),
        )
        statusText = ui.statusText(TAG_STATUS)
        subtitleText = ui.captionText(TAG_SUBTITLE)
        stageCard.addView(statusText)
        stageCard.addView(subtitleText)
        column.addView(stageCard)

        val sceneCard = ui.card("Scenes")
        sceneCard.addView(
            ui.buttonRow(
                ShowcaseScene.entries.take(2).map { scene ->
                    ui.toggleButton(scene.label, scene.tag) {
                        updateConfig(config.selectScene(scene))
                    }.also { sceneButtons[scene] = it }
                },
            ),
        )
        sceneCard.addView(
            ui.buttonRow(
                ShowcaseScene.entries.drop(2).map { scene ->
                    ui.toggleButton(scene.label, scene.tag) {
                        updateConfig(config.selectScene(scene))
                    }.also { sceneButtons[scene] = it }
                },
            ),
        )
        column.addView(sceneCard)

        val tintCard = ui.card("currentColor Tint & RTL Mirroring")
        tintCard.addView(
            ui.buttonRow(
                ShowcaseTint.entries.map { tint ->
                    ui.toggleButton(tint.label, tint.tag) {
                        updateConfig(config.copy(tint = tint))
                    }.also { tintButtons[tint] = it }
                },
            ),
        )
        rtlButton = ui.toggleButton("Direction: LTR", TAG_BTN_RTL) {
            updateConfig(config.toggleRtl())
        }
        mirrorButton = ui.toggleButton("Mirror: OFF", TAG_BTN_MIRROR) {
            updateConfig(config.toggleMirrorDirectional())
        }
        tintCard.addView(ui.buttonRow(listOf(rtlButton, mirrorButton)))
        column.addView(tintCard)

        val fitCard = ui.card("Container Fit & ViewBox Zoom")
        fitCard.addView(
            ui.buttonRow(
                ShowcaseFitMode.entries.map { fit ->
                    ui.toggleButton(fit.label, fit.tag) {
                        updateConfig(config.copy(fitMode = fit))
                    }.also { fitButtons[fit] = it }
                },
            ),
        )
        fitCard.addView(
            ui.buttonRow(
                ShowcaseZoom.entries.map { zoom ->
                    ui.toggleButton(zoom.label, zoom.tag) {
                        updateConfig(config.copy(zoom = zoom))
                    }.also { zoomButtons[zoom] = it }
                },
            ),
        )
        column.addView(fitCard)

        return page.root
    }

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
