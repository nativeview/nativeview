package io.github.nativeview.canvas.example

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
 * Standalone Android Views showcase exercising [io.github.nativeview.modules.canvas.NvCanvasAndroidComponent]
 * inside [io.github.nativeview.android.NvSceneRenderer] across all 4 draw-list scenes, 3 palettes,
 * zoom levels, clip masks, and generation-bumped frame steps.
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
    private val paletteButtons = LinkedHashMap<ShowcasePalette, Button>()
    private val zoomButtons = LinkedHashMap<ShowcaseZoom, Button>()
    private lateinit var clipButton: Button

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = ShowcaseViews(this)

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
        stageHost = StageHost(this, stageFrame, ui.density)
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
        for ((palette, button) in paletteButtons) {
            ui.styleToggle(button, palette == config.palette)
        }
        for ((zoom, button) in zoomButtons) {
            ui.styleToggle(button, zoom == config.zoom)
        }
        clipButton.text = if (config.clipEnabled) "Clip Mask: ON" else "Clip Mask: OFF"
        ui.styleToggle(clipButton, config.clipEnabled)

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
        val page = ui.page(
            TAG_ROOT,
            "NativeView Canvas Showcase",
            "NvCanvasAndroidComponent + NvSceneRenderer (flat nv.res.draw_list streaming)",
        )
        val column = page.column

        val stageCard = ui.card("Live Canvas Stage")
        stageFrame = StageFrame(this, StageHost.DEFAULT_STAGE_WIDTH_DP, StageHost.DEFAULT_STAGE_HEIGHT_DP) {
            if (::stageHost.isInitialized && !stageHost.isDisposed) applyConfig()
        }.apply {
            tag = TAG_STAGE
            setBackgroundColor(Color.parseColor("#0D1524"))
        }
        stageCard.addView(
            stageFrame,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ui.dp(200)),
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
                        updateConfig(config.copy(scene = scene))
                    }.also { sceneButtons[scene] = it }
                },
            ),
        )
        sceneCard.addView(
            ui.buttonRow(
                ShowcaseScene.entries.drop(2).map { scene ->
                    ui.toggleButton(scene.label, scene.tag) {
                        updateConfig(config.copy(scene = scene))
                    }.also { sceneButtons[scene] = it }
                },
            ),
        )
        column.addView(sceneCard)

        val paletteCard = ui.card("Palettes & Zoom")
        paletteCard.addView(
            ui.buttonRow(
                ShowcasePalette.entries.map { palette ->
                    ui.toggleButton(palette.label, palette.tag) {
                        updateConfig(config.copy(palette = palette))
                    }.also { paletteButtons[palette] = it }
                },
            ),
        )
        paletteCard.addView(
            ui.buttonRow(
                ShowcaseZoom.entries.map { zoom ->
                    ui.toggleButton(zoom.label, zoom.tag) {
                        updateConfig(config.copy(zoom = zoom))
                    }.also { zoomButtons[zoom] = it }
                },
            ),
        )
        column.addView(paletteCard)

        val actionCard = ui.card("Clip & Frame Controls")
        clipButton = ui.toggleButton("Clip Mask", TAG_BTN_CLIP) {
            updateConfig(config.toggleClip())
        }
        val stepBtn = ui.toggleButton("Step Frame (+1)", TAG_BTN_STEP_FRAME) {
            updateConfig(config.stepFrame())
        }
        val resetBtn = ui.toggleButton("Reset Phase", TAG_BTN_RESET) {
            updateConfig(config.resetPhase())
        }
        actionCard.addView(ui.buttonRow(listOf(clipButton, stepBtn, resetBtn)))
        column.addView(actionCard)

        return page.root
    }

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
