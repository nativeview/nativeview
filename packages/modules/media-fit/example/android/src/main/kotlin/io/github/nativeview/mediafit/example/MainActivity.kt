package io.github.nativeview.mediafit.example

import android.app.Activity
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.util.TypedValue
import android.view.Gravity
import android.view.ViewGroup
import android.widget.Button
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import kotlin.math.roundToInt

/**
 * Standalone zero-AndroidX Android Views showcase for `nativeview-media-fit-android`
 * (`NvMediaFitValues` + `MediaFitPlacement`).
 */
class MainActivity : Activity() {
    var state: ShowcaseState = ShowcaseState()
        private set

    var evaluation: FitEvaluation = state.evaluate()
        private set

    lateinit var stageView: MediaFitStageView
        private set

    lateinit var summaryText: TextView
        private set

    lateinit var telemetryText: TextView
        private set

    val fitButtons = LinkedHashMap<FitPreset, Button>()
    val samplingButtons = LinkedHashMap<SamplingPreset, Button>()
    val sourceButtons = LinkedHashMap<SourcePreset, Button>()
    val containerButtons = LinkedHashMap<ContainerPreset, Button>()
    val maxEdgeButtons = LinkedHashMap<MaxEdgePreset, Button>()

    private val chipBackgrounds = HashMap<Button, GradientDrawable>()

    private fun safeDensity(): Float =
        resources.displayMetrics.density.takeIf { it.isFinite() && it > 0f } ?: 1f

    private fun dp(value: Float): Int =
        (value * safeDensity()).roundToInt().coerceAtLeast(1)

    private fun <E : Enum<E>> restoreEnum(
        bundle: Bundle,
        key: String,
        entries: List<E>,
        fallback: E,
    ): E {
        val name = bundle.getString(key) ?: return fallback
        return entries.firstOrNull { it.name == name } ?: fallback
    }

    private fun restoreState(savedInstanceState: Bundle?): ShowcaseState {
        if (savedInstanceState == null) return ShowcaseState()
        return ShowcaseState(
            fit = restoreEnum(savedInstanceState, KEY_FIT, FitPreset.entries, FitPreset.Cover),
            sampling = restoreEnum(savedInstanceState, KEY_SAMPLING, SamplingPreset.entries, SamplingPreset.Auto),
            source = restoreEnum(savedInstanceState, KEY_SOURCE, SourcePreset.entries, SourcePreset.Landscape16x9),
            container = restoreEnum(savedInstanceState, KEY_CONTAINER, ContainerPreset.entries, ContainerPreset.Wide),
            maxEdge = restoreEnum(savedInstanceState, KEY_MAX_EDGE, MaxEdgePreset.entries, MaxEdgePreset.Full),
        )
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        state = restoreState(savedInstanceState)

        val scroll = ScrollView(this).apply {
            setBackgroundColor(Color.rgb(11, 17, 32))
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val pad = dp(16f)
            setPadding(pad, pad, pad, pad)
        }
        scroll.addView(
            root,
            ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
        )

        root.addView(
            TextView(this).apply {
                text = "nativeview-media-fit · Android Showcase"
                setTextColor(Color.rgb(248, 250, 252))
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
                setTypeface(null, Typeface.BOLD)
            },
        )

        summaryText = TextView(this).apply {
            setTextColor(Color.rgb(56, 189, 248))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            typeface = Typeface.MONOSPACE
            setPadding(0, dp(4f), 0, dp(10f))
        }
        root.addView(summaryText)

        fun addChipRow(label: String, populate: (LinearLayout) -> Unit) {
            val row = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setPadding(0, dp(2f), 0, dp(4f))
            }
            val lbl = TextView(this).apply {
                text = label
                setTextColor(Color.rgb(148, 163, 184))
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
                layoutParams = LinearLayout.LayoutParams(dp(72f), ViewGroup.LayoutParams.WRAP_CONTENT)
            }
            row.addView(lbl)
            val hs = HorizontalScrollView(this).apply {
                isHorizontalScrollBarEnabled = false
                layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
            }
            val inner = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            populate(inner)
            hs.addView(inner)
            row.addView(hs)
            root.addView(row)
        }

        val chipCornerRadius = dp(6f).toFloat()

        fun makeChipButton(label: String, onClick: () -> Unit): Button = Button(this).apply {
            text = label
            isAllCaps = false
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            setPadding(dp(10f), dp(4f), dp(10f), dp(4f))
            minWidth = 0
            minimumWidth = 0
            minHeight = dp(32f)
            minimumHeight = dp(32f)
            val chipBg = GradientDrawable().apply {
                cornerRadius = chipCornerRadius
            }
            background = chipBg
            chipBackgrounds[this] = chipBg
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply {
                marginEnd = dp(6f)
            }
            setOnClickListener { onClick() }
        }

        addChipRow("Fit") { row ->
            for (preset in FitPreset.entries) {
                val btn = makeChipButton(preset.label) { updateState(state.copy(fit = preset)) }
                fitButtons[preset] = btn
                row.addView(btn)
            }
        }

        addChipRow("Sampling") { row ->
            for (preset in SamplingPreset.entries) {
                val btn = makeChipButton(preset.label) { updateState(state.copy(sampling = preset)) }
                samplingButtons[preset] = btn
                row.addView(btn)
            }
        }

        addChipRow("Source") { row ->
            for (preset in SourcePreset.entries) {
                val btn = makeChipButton(preset.label) { updateState(state.copy(source = preset)) }
                sourceButtons[preset] = btn
                row.addView(btn)
            }
        }

        addChipRow("Box") { row ->
            for (preset in ContainerPreset.entries) {
                val btn = makeChipButton(preset.label) { updateState(state.copy(container = preset)) }
                containerButtons[preset] = btn
                row.addView(btn)
            }
        }

        addChipRow("MaxEdge") { row ->
            for (preset in MaxEdgePreset.entries) {
                val btn = makeChipButton(preset.label) { updateState(state.copy(maxEdge = preset)) }
                maxEdgeButtons[preset] = btn
                row.addView(btn)
            }
        }

        val stageWell = FrameLayout(this).apply {
            val pad = dp(12f)
            setPadding(pad, pad, pad, pad)
            background = GradientDrawable().apply {
                setColor(Color.rgb(15, 23, 42))
                setStroke(dp(1f), Color.rgb(51, 65, 85))
                cornerRadius = dp(10f).toFloat()
            }
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply {
                topMargin = dp(10f)
                bottomMargin = dp(10f)
            }
        }

        stageView = MediaFitStageView(this)
        stageWell.addView(
            stageView,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
                Gravity.CENTER,
            ),
        )
        root.addView(stageWell)

        val telemetryCard = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val pad = dp(12f)
            setPadding(pad, pad, pad, pad)
            background = GradientDrawable().apply {
                setColor(Color.rgb(30, 41, 59))
                setStroke(dp(1f), Color.rgb(51, 65, 85))
                cornerRadius = dp(10f).toFloat()
            }
        }
        telemetryText = TextView(this).apply {
            setTextColor(Color.rgb(248, 250, 252))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            typeface = Typeface.MONOSPACE
        }
        telemetryCard.addView(telemetryText)
        root.addView(telemetryCard)

        setContentView(scroll)
        applyState()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(KEY_FIT, state.fit.name)
        outState.putString(KEY_SAMPLING, state.sampling.name)
        outState.putString(KEY_SOURCE, state.source.name)
        outState.putString(KEY_CONTAINER, state.container.name)
        outState.putString(KEY_MAX_EDGE, state.maxEdge.name)
    }

    fun updateState(next: ShowcaseState) {
        state = next
        applyState()
    }

    private fun applyState() {
        val eval = state.evaluate()
        evaluation = eval

        stageView.applyEvaluation(eval)
        summaryText.text = eval.summaryLine()
        telemetryText.text = eval.telemetryText()
        refreshChipStyles()
    }

    private fun refreshChipStyles() {
        val stroke = dp(1f)
        fun <T> styleGroup(buttons: Map<T, Button>, selected: T) {
            for ((key, btn) in buttons) {
                val active = key == selected
                btn.setTextColor(if (active) Color.rgb(15, 23, 42) else Color.rgb(226, 232, 240))
                val bg = chipBackgrounds[btn]
                if (bg != null) {
                    bg.setColor(if (active) Color.rgb(56, 189, 248) else Color.rgb(30, 41, 59))
                    bg.setStroke(stroke, if (active) Color.rgb(125, 211, 252) else Color.rgb(71, 85, 105))
                }
            }
        }
        styleGroup(fitButtons, state.fit)
        styleGroup(samplingButtons, state.sampling)
        styleGroup(sourceButtons, state.source)
        styleGroup(containerButtons, state.container)
        styleGroup(maxEdgeButtons, state.maxEdge)
    }

    override fun onDestroy() {
        if (::stageView.isInitialized) {
            stageView.dispose()
        }
        super.onDestroy()
    }

    private companion object {
        const val KEY_FIT = "media_fit.fit"
        const val KEY_SAMPLING = "media_fit.sampling"
        const val KEY_SOURCE = "media_fit.source"
        const val KEY_CONTAINER = "media_fit.container"
        const val KEY_MAX_EDGE = "media_fit.max_edge"
    }
}
