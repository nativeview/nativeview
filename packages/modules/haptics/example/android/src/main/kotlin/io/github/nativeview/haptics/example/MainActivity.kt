package io.github.nativeview.haptics.example

import android.app.Activity
import android.graphics.Typeface
import android.os.Build
import android.os.Bundle
import android.view.View
import android.widget.ArrayAdapter
import android.widget.Button
import android.widget.CheckBox
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.Spinner
import android.widget.Switch
import android.widget.TextView
import io.github.nativeview.haptics.AndroidHapticsHost
import io.github.nativeview.hybrid.HapticStyle
import io.github.nativeview.hybrid.ImpactStyle
import io.github.nativeview.hybrid.NotificationHaptic

class MainActivity : Activity() {
    internal lateinit var host: AndroidHapticsHost
    internal lateinit var controller: ShowcaseController
    internal lateinit var hapticView: View

    private lateinit var statusView: TextView
    private lateinit var logView: TextView
    private lateinit var muteBox: CheckBox
    private lateinit var autoPrepareBox: CheckBox
    private lateinit var declarativeSwitch: Switch
    private lateinit var prepareSpinner: Spinner
    private val detentButtons = ArrayList<Button>()
    private var syncingUi = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        host = AndroidHapticsHost(applicationContext, activity = this)
        controller = ShowcaseController(host, surfaceToken = ShowcaseController.DEFAULT_SURFACE_TOKEN)
        if (savedInstanceState != null) {
            controller.restoreToggleState(
                isMuted = savedInstanceState.getBoolean(STATE_MUTED, false),
                autoPrepare = savedInstanceState.getBoolean(STATE_AUTO_PREPARE, false),
                switchOn = savedInstanceState.getBoolean(STATE_SWITCH_ON, false),
                selectedDetent = savedInstanceState.getInt(STATE_SELECTED_DETENT, 2),
            )
        }

        val root = buildUi()
        hapticView = root
        host.attachView(ShowcaseController.DEFAULT_SURFACE_TOKEN, hapticView)
        setContentView(root)

        controller.onChanged = { renderState() }
        renderState()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(STATE_MUTED, controller.isMuted)
        outState.putBoolean(STATE_AUTO_PREPARE, controller.autoPrepare)
        outState.putBoolean(STATE_SWITCH_ON, controller.switchOn)
        outState.putInt(STATE_SELECTED_DETENT, controller.selectedDetent)
    }

    override fun onDestroy() {
        controller.onChanged = null
        host.detachView(ShowcaseController.DEFAULT_SURFACE_TOKEN)
        host.attachActivity(null)
        super.onDestroy()
    }

    private fun buildUi(): View {
        val pad = dp(16)
        val container = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
        }

        container.addView(TextView(this).apply {
            text = "NativeView Haptics (Android)"
            textSize = 20f
            setTypeface(null, Typeface.BOLD)
        })

        container.addView(TextView(this).apply {
            text = "Host: AndroidHapticsHost (View.performHapticFeedback / Vibrator, API ${Build.VERSION.SDK_INT})"
            textSize = 13f
            setPadding(0, dp(4), 0, dp(10))
        })

        statusView = TextView(this).apply {
            tag = TAG_STATUS_SUMMARY
            textSize = 14f
            setPadding(0, 0, 0, dp(10))
        }
        container.addView(statusView)

        val controlsRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
        }
        muteBox = CheckBox(this).apply {
            tag = TAG_MUTE_TOGGLE
            text = "Mute"
            setOnCheckedChangeListener { _, checked ->
                if (!syncingUi) controller.isMuted = checked
            }
        }
        autoPrepareBox = CheckBox(this).apply {
            tag = TAG_AUTO_PREPARE_TOGGLE
            text = "Auto-prepare"
            setOnCheckedChangeListener { _, checked ->
                if (!syncingUi) controller.autoPrepare = checked
            }
        }
        val clearBtn = Button(this).apply {
            tag = TAG_CLEAR_LOG
            text = "Clear Log"
            setOnClickListener { controller.clearLog() }
        }
        controlsRow.addView(muteBox)
        controlsRow.addView(autoPrepareBox)
        controlsRow.addView(clearBtn)
        container.addView(controlsRow)

        container.addView(sectionHeader("Impact Styles (5)"))
        container.addView(buttonWrap(ImpactStyle.entries.map { style ->
            Button(this).apply {
                tag = "impact_${style.name}"
                text = style.name
                setOnClickListener { controller.triggerImpact(style) }
            }
        }))

        container.addView(sectionHeader("Notification Haptics (3)"))
        container.addView(buttonWrap(NotificationHaptic.entries.map { kind ->
            Button(this).apply {
                tag = "notification_${kind.name}"
                text = kind.name
                setOnClickListener { controller.triggerNotification(kind) }
            }
        }))

        container.addView(sectionHeader("Selection"))
        container.addView(Button(this).apply {
            tag = TAG_SELECTION
            text = "Selection Tick"
            setOnClickListener { controller.triggerSelection() }
        })

        container.addView(sectionHeader("Declarative Interactions (6)"))
        container.addView(buttonWrap(DeclarativeInteraction.entries.map { interaction ->
            Button(this).apply {
                tag = "declarative_${interaction.tagKey}"
                text = interaction.label
                setOnClickListener { controller.triggerDeclarative(interaction) }
            }
        }))

        declarativeSwitch = Switch(this).apply {
            tag = TAG_DECLARATIVE_SWITCH
            text = "Interactive Switch (toggleOn / toggleOff)"
            setOnCheckedChangeListener { _, checked ->
                if (!syncingUi) controller.setSwitchOn(checked)
            }
        }
        container.addView(declarativeSwitch)

        val detentRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
        }
        detentButtons.clear()
        for (i in 0 until ShowcaseController.SNAP_DETENT_COUNT) {
            val btn = Button(this).apply {
                tag = "detent_$i"
                text = "Snap ${i + 1}"
                setOnClickListener { controller.selectSnapDetent(i) }
            }
            detentButtons.add(btn)
            detentRow.addView(btn)
        }
        container.addView(detentRow)

        container.addView(sectionHeader("Prepare (${HapticStyle.entries.size} HapticStyle values)"))
        prepareSpinner = Spinner(this).apply {
            tag = TAG_PREPARE_SPINNER
            adapter = ArrayAdapter(
                this@MainActivity,
                android.R.layout.simple_spinner_dropdown_item,
                HapticStyle.entries.map { it.name },
            )
        }
        container.addView(prepareSpinner)

        val prepareRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
        }
        prepareRow.addView(Button(this).apply {
            tag = TAG_PREPARE_SELECTED
            text = "Prepare Selected"
            setOnClickListener {
                val style = HapticStyle.entries.getOrElse(prepareSpinner.selectedItemPosition) {
                    HapticStyle.Selection
                }
                controller.prepare(style)
            }
        })
        prepareRow.addView(Button(this).apply {
            tag = TAG_PREPARE_ALL
            text = "Prepare All (${HapticStyle.entries.size})"
            setOnClickListener { controller.prepareAllStyles() }
        })
        container.addView(prepareRow)

        container.addView(sectionHeader("Live Trigger Log"))
        logView = TextView(this).apply {
            tag = TAG_TRIGGER_LOG
            typeface = Typeface.MONOSPACE
            textSize = 12f
        }
        container.addView(logView)

        return ScrollView(this).apply {
            addView(container)
        }
    }

    private fun sectionHeader(title: String): TextView = TextView(this).apply {
        text = title
        textSize = 15f
        setTypeface(null, Typeface.BOLD)
        setPadding(0, dp(12), 0, dp(4))
    }

    private fun buttonWrap(buttons: List<Button>): LinearLayout {
        val outer = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
        }
        val rowSize = 3
        for (start in buttons.indices step rowSize) {
            val row = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
            }
            val end = minOf(start + rowSize, buttons.size)
            for (i in start until end) {
                row.addView(buttons[i])
            }
            outer.addView(row)
        }
        return outer
    }

    private fun renderState() {
        syncingUi = true
        try {
            if (muteBox.isChecked != controller.isMuted) {
                muteBox.isChecked = controller.isMuted
            }
            if (autoPrepareBox.isChecked != controller.autoPrepare) {
                autoPrepareBox.isChecked = controller.autoPrepare
            }
            if (declarativeSwitch.isChecked != controller.switchOn) {
                declarativeSwitch.isChecked = controller.switchOn
            }
            for ((idx, btn) in detentButtons.withIndex()) {
                btn.text = if (idx == controller.selectedDetent) "[Snap ${idx + 1}]" else "Snap ${idx + 1}"
            }
            val errSuffix = controller.lastError?.let { " | Last error: $it" } ?: ""
            val muteLabel = if (controller.isMuted) "MUTED" else "ACTIVE"
            statusView.text =
                "State: $muteLabel | Fired: ${controller.totalFiredCount} | Prepared: ${controller.preparedCount}$errSuffix"
            val entries = controller.entries
            logView.text = if (entries.isEmpty()) {
                "No haptic triggers yet. Tap any button above."
            } else {
                entries.joinToString("\n") { it.formatLine() }
            }
        } finally {
            syncingUi = false
        }
    }

    private fun dp(value: Int): Int =
        (value * resources.displayMetrics.density).toInt()

    companion object {
        private const val STATE_MUTED = "state_muted"
        private const val STATE_AUTO_PREPARE = "state_auto_prepare"
        private const val STATE_SWITCH_ON = "state_switch_on"
        private const val STATE_SELECTED_DETENT = "state_selected_detent"

        const val TAG_STATUS_SUMMARY = "status_summary"
        const val TAG_MUTE_TOGGLE = "mute_toggle"
        const val TAG_AUTO_PREPARE_TOGGLE = "auto_prepare_toggle"
        const val TAG_CLEAR_LOG = "clear_log"
        const val TAG_SELECTION = "selection"
        const val TAG_DECLARATIVE_SWITCH = "declarative_switch"
        const val TAG_PREPARE_SPINNER = "prepare_spinner"
        const val TAG_PREPARE_SELECTED = "prepare_selected"
        const val TAG_PREPARE_ALL = "prepare_all"
        const val TAG_TRIGGER_LOG = "trigger_log"
    }
}
