package io.github.nativeview.image.example

import android.app.Activity
import android.graphics.Color
import android.os.Bundle
import android.util.TypedValue
import android.view.ViewGroup
import android.widget.Button
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import kotlin.math.roundToInt

/**
 * Zero-AndroidX standalone Android Views showcase for `nativeview-image`
 * (`NvImageAndroidComponent` + `NvBitmapCache` + `NvSceneRenderer`).
 */
class MainActivity : Activity() {
    var config: ShowcaseConfig = ShowcaseConfig()
        private set

    lateinit var stageHost: StageHost
        private set

    lateinit var statusText: TextView
        private set

    val presetButtons = LinkedHashMap<ShowcasePreset, Button>()
    val fitButtons = LinkedHashMap<ShowcaseFit, Button>()
    val samplingButtons = LinkedHashMap<ShowcaseSampling, Button>()
    val tintButtons = LinkedHashMap<ShowcaseTint, Button>()
    val stageButtons = LinkedHashMap<ShowcaseStage, Button>()
    lateinit var roundedButton: Button
        private set

    private fun dp(value: Float): Int =
        (value * resources.displayMetrics.density).roundToInt()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val scroll = ScrollView(this).apply {
            setBackgroundColor(Color.rgb(11, 17, 32))
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16f), dp(16f), dp(16f), dp(16f))
        }
        scroll.addView(root)

        val title = TextView(this).apply {
            text = "nativeview-image · Android Showcase"
            setTextColor(Color.rgb(248, 250, 252))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
        }
        root.addView(title)

        statusText = TextView(this).apply {
            setTextColor(Color.rgb(148, 163, 184))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            setPadding(0, dp(4f), 0, dp(12f))
        }
        root.addView(statusText)

        fun addChipRow(label: String, populate: (LinearLayout) -> Unit) {
            val row = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                setPadding(0, dp(2f), 0, dp(4f))
            }
            val lbl = TextView(this).apply {
                text = label
                setTextColor(Color.rgb(148, 163, 184))
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
                layoutParams = LinearLayout.LayoutParams(dp(64f), ViewGroup.LayoutParams.WRAP_CONTENT)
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

        fun makeButton(text: String, onClick: () -> Unit): Button = Button(this).apply {
            this.text = text
            isAllCaps = false
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            setOnClickListener { onClick() }
        }

        addChipRow("Preset") { row ->
            for (p in ShowcasePreset.entries) {
                val b = makeButton(p.label) { updateConfig(config.copy(preset = p)) }
                presetButtons[p] = b
                row.addView(b)
            }
        }
        addChipRow("Fit") { row ->
            for (f in ShowcaseFit.entries) {
                val b = makeButton(f.label) { updateConfig(config.copy(fit = f)) }
                fitButtons[f] = b
                row.addView(b)
            }
        }
        addChipRow("Sample") { row ->
            for (s in ShowcaseSampling.entries) {
                val b = makeButton(s.label) { updateConfig(config.copy(sampling = s)) }
                samplingButtons[s] = b
                row.addView(b)
            }
        }
        addChipRow("Tint") { row ->
            for (t in ShowcaseTint.entries) {
                val b = makeButton(t.label) { updateConfig(config.copy(tint = t)) }
                tintButtons[t] = b
                row.addView(b)
            }
        }
        addChipRow("Stage") { row ->
            for (st in ShowcaseStage.entries) {
                val b = makeButton(st.label) { updateConfig(config.copy(stage = st)) }
                stageButtons[st] = b
                row.addView(b)
            }
            roundedButton = makeButton("Rounded 18px") {
                updateConfig(config.copy(rounded = !config.rounded))
            }
            row.addView(roundedButton)
        }

        val stageContainer = FrameLayout(this).apply {
            setBackgroundColor(STAGE_BACKDROP_ARGB)
            layoutParams = LinearLayout.LayoutParams(
                dp(StageHost.DEFAULT_STAGE_WIDTH_DP),
                dp(StageHost.DEFAULT_STAGE_HEIGHT_DP),
            ).apply {
                topMargin = dp(12f)
            }
        }
        root.addView(stageContainer)

        stageHost = StageHost(this, stageContainer, resources.displayMetrics.density)
        setContentView(scroll)
        updateConfig(config)
    }

    fun updateConfig(next: ShowcaseConfig, useDataUri: Boolean = false) {
        config = next
        statusText.text = next.altText
        roundedButton.text = if (next.rounded) "Rounded: On" else "Rounded: Off"
        stageHost.apply(next, useDataUri = useDataUri)
    }

    override fun onDestroy() {
        if (::stageHost.isInitialized) {
            stageHost.dispose()
        }
        super.onDestroy()
    }
}
