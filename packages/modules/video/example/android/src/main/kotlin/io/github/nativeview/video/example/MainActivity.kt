package io.github.nativeview.video.example

import android.app.Activity
import android.graphics.Color
import android.graphics.Typeface
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import io.github.nativeview.video.generated.NvVideoTables.Values.VideoResizeMode
import java.util.Locale

class MainActivity : Activity() {
    internal lateinit var controller: ShowcaseController

    private lateinit var stageContainer: FrameLayout
    private lateinit var surfaceSizeReadout: TextView
    private lateinit var sourceInput: EditText
    private lateinit var seekInput: EditText
    private lateinit var mutedToggle: CheckBox
    private lateinit var loopingToggle: CheckBox
    private lateinit var bgAudioToggle: CheckBox
    private lateinit var controlsToggle: CheckBox
    private lateinit var statusReadoutView: TextView
    private lateinit var logView: TextView

    private var syncingWidgets: Boolean = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val restoredDriver = savedInstanceState?.getString(STATE_DRIVER_MODE)
            ?.let { name -> DriverMode.entries.firstOrNull { it.name == name } }
            ?: DriverMode.Offline

        controller = ShowcaseController(
            context = this,
            initialDriverMode = restoredDriver,
            surfaceToken = ShowcaseController.DEFAULT_SURFACE_TOKEN,
        )

        if (savedInstanceState != null) {
            controller.restoreControls(
                driver = restoredDriver,
                uri = savedInstanceState.getString(STATE_ACTIVE_SOURCE_URI, Presets.safeSources.first().uri),
                fitMode = savedInstanceState.getInt(STATE_RESIZE_MODE, VideoResizeMode.CONTAIN),
                controls = savedInstanceState.getBoolean(STATE_CONTROLS_ENABLED, true),
                vol = savedInstanceState.getFloat(STATE_VOLUME, Presets.DEFAULT_VOLUME),
                isMuted = savedInstanceState.getBoolean(STATE_MUTED, false),
                isLooping = savedInstanceState.getBoolean(STATE_LOOPING, false),
                rate = savedInstanceState.getFloat(STATE_PLAYBACK_RATE, Presets.DEFAULT_RATE),
                backgroundAudio = savedInstanceState.getBoolean(STATE_ALLOW_BG_AUDIO, false),
            )
        }

        setContentView(buildUi(savedInstanceState))
        controller.onChanged = { renderState() }
        controller.attachStage(stageContainer)
        controller.queryCapabilities()
        if (savedInstanceState == null) {
            val initialUri = if (controller.driverMode == DriverMode.MediaPlayer) "" else controller.sourceUri
            controller.createSession(uri = initialUri, autoplay = false)
        } else if (savedInstanceState.getBoolean(STATE_HAS_ACTIVE_SESSION, true)) {
            controller.createSession(uri = controller.sourceUri, autoplay = false)
        }
        renderState()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        if (!::controller.isInitialized) return
        outState.putString(STATE_DRIVER_MODE, controller.driverMode.name)
        outState.putString(STATE_ACTIVE_SOURCE_URI, controller.sourceUri)
        outState.putString(STATE_DRAFT_SOURCE_URI, sourceInput.text.toString())
        outState.putBoolean(STATE_HAS_ACTIVE_SESSION, controller.activeSessionId > 0)
        outState.putString(STATE_SEEK_INPUT, seekInput.text.toString())
        outState.putInt(STATE_RESIZE_MODE, controller.resizeMode)
        outState.putBoolean(STATE_CONTROLS_ENABLED, controller.controlsEnabled)
        outState.putFloat(STATE_VOLUME, controller.volume)
        outState.putBoolean(STATE_MUTED, controller.muted)
        outState.putBoolean(STATE_LOOPING, controller.looping)
        outState.putFloat(STATE_PLAYBACK_RATE, controller.playbackRate)
        outState.putBoolean(STATE_ALLOW_BG_AUDIO, controller.allowBackgroundAudio)
    }

    override fun onDestroy() {
        if (::controller.isInitialized) {
            controller.shutdown()
        }
        super.onDestroy()
    }

    private fun buildUi(savedInstanceState: Bundle?): View {
        val pad = dp(14)
        val container = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
        }

        container.addView(TextView(this).apply {
            text = "NativeView Video (Android)"
            textSize = 20f
            setTypeface(null, Typeface.BOLD)
        })

        container.addView(TextView(this).apply {
            tag = TAG_POLICY_SUMMARY
            text = "Host: AndroidVideoHost (VideoPlayerContainerView + SurfaceView)\n${Presets.policySummary()}"
            textSize = 12f
            setPadding(0, dp(4), 0, dp(8))
        })

        container.addView(sectionHeader("Backend Driver"))
        container.addView(buttonRow(DriverMode.entries.map { mode ->
            Button(this).apply {
                tag = "driver_${mode.tagKey}"
                text = mode.label
                setOnClickListener { controller.switchDriver(mode) }
            }
        }))

        stageContainer = FrameLayout(this).apply {
            tag = TAG_VIDEO_STAGE
            setBackgroundColor(Color.parseColor("#0F172A"))
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                dp(220),
            )
        }
        container.addView(stageContainer)

        surfaceSizeReadout = TextView(this).apply {
            tag = TAG_SURFACE_SIZE_READOUT
            typeface = Typeface.MONOSPACE
            textSize = 12f
            setPadding(0, dp(4), 0, dp(4))
        }
        container.addView(surfaceSizeReadout)

        container.addView(sectionHeader("Session & Capabilities"))
        container.addView(buttonRow(listOf(
            Button(this).apply {
                tag = TAG_BTN_CREATE_SESSION
                text = "Create Session"
                setOnClickListener { controller.createSession(uri = sourceInput.text.toString()) }
            },
            Button(this).apply {
                tag = TAG_BTN_CLOSE_SESSION
                text = "Close Session"
                setOnClickListener { controller.closeSession() }
            },
            Button(this).apply {
                tag = TAG_BTN_CAPABILITIES
                text = "Capabilities"
                setOnClickListener { controller.queryCapabilities() }
            },
        )))

        container.addView(sectionHeader("Media Source & Presets"))
        sourceInput = EditText(this).apply {
            tag = TAG_INPUT_SOURCE
            setText(savedInstanceState?.getString(STATE_DRAFT_SOURCE_URI) ?: controller.sourceUri)
        }
        container.addView(sourceInput)
        container.addView(buttonRow(listOf(
            Button(this).apply {
                tag = TAG_BTN_SET_SOURCE
                text = "Apply Source"
                setOnClickListener { controller.setSource(sourceInput.text.toString()) }
            },
            Button(this).apply {
                tag = TAG_BTN_REFRESH_STATUS
                text = "Refresh State"
                setOnClickListener { controller.refreshSnapshot() }
            },
        )))
        container.addView(buttonRow(Presets.safeSources.map { preset ->
            Button(this).apply {
                tag = "preset_${preset.tagKey}"
                text = preset.label
                setOnClickListener {
                    sourceInput.setText(preset.uri)
                    if (preset.uri.isEmpty() || controller.activeSessionId <= 0) {
                        controller.createSession(uri = preset.uri)
                    } else {
                        controller.setSource(preset.uri)
                    }
                }
            }
        }))

        container.addView(sectionHeader("Playback & Seek"))
        container.addView(buttonRow(listOf(
            Button(this).apply {
                tag = TAG_BTN_PLAY
                text = "Play"
                setOnClickListener { controller.play() }
            },
            Button(this).apply {
                tag = TAG_BTN_PAUSE
                text = "Pause"
                setOnClickListener { controller.pause() }
            },
            Button(this).apply {
                tag = TAG_BTN_SEEK_DEMO
                text = "Seek 15s"
                setOnClickListener { controller.seekTo(Presets.DEFAULT_SEEK_TARGET_MS) }
            },
        )))
        seekInput = EditText(this).apply {
            tag = TAG_INPUT_SEEK_MS
            setText(
                savedInstanceState?.getString(STATE_SEEK_INPUT)
                    ?: Presets.DEFAULT_SEEK_TARGET_MS.toString()
            )
        }
        container.addView(seekInput)
        container.addView(buttonRow(listOf(
            Button(this).apply {
                tag = TAG_BTN_SEEK_CUSTOM
                text = "Seek ms"
                setOnClickListener {
                    val raw = seekInput.text.toString().trim()
                    val target = raw.toLongOrNull()
                    if (target == null || target < 0L) {
                        controller.reportInvalidSeekInput(raw)
                    } else {
                        controller.seekTo(target)
                    }
                }
            },
        )))

        container.addView(sectionHeader("Playback Rate"))
        container.addView(buttonRow(Presets.rateOptions.map { opt ->
            Button(this).apply {
                tag = "rate_${opt.tagKey}"
                text = opt.label
                setOnClickListener { controller.setPlaybackRate(opt.rate) }
            }
        }))

        container.addView(sectionHeader("Audio & Loop"))
        container.addView(buttonRow(Presets.volumeOptions.map { opt ->
            Button(this).apply {
                tag = "volume_${opt.tagKey}"
                text = opt.label
                setOnClickListener { controller.setVolume(opt.volume) }
            }
        }))
        mutedToggle = CheckBox(this).apply {
            tag = TAG_TOGGLE_MUTED
            text = "Muted"
            isChecked = controller.muted
            setOnCheckedChangeListener { _, checked ->
                if (!syncingWidgets) controller.setMuted(checked)
            }
        }
        loopingToggle = CheckBox(this).apply {
            tag = TAG_TOGGLE_LOOPING
            text = "Looping"
            isChecked = controller.looping
            setOnCheckedChangeListener { _, checked ->
                if (!syncingWidgets) controller.setLooping(checked)
            }
        }
        bgAudioToggle = CheckBox(this).apply {
            tag = TAG_TOGGLE_BG_AUDIO
            text = "Allow Background Audio"
            isChecked = controller.allowBackgroundAudio
            setOnCheckedChangeListener { _, checked ->
                if (!syncingWidgets) controller.setAllowBackgroundAudio(checked)
            }
        }
        container.addView(mutedToggle)
        container.addView(loopingToggle)
        container.addView(bgAudioToggle)

        container.addView(sectionHeader("Presentation (VideoResizeMode & SurfaceSizing)"))
        container.addView(buttonRow(Presets.resizeOptions.map { opt ->
            Button(this).apply {
                tag = "resize_${opt.tagKey}"
                text = opt.label
                setOnClickListener { controller.setResizeMode(opt.mode) }
            }
        }))
        controlsToggle = CheckBox(this).apply {
            tag = TAG_TOGGLE_CONTROLS
            text = "Show Controls"
            isChecked = controller.controlsEnabled
            setOnCheckedChangeListener { _, checked ->
                if (!syncingWidgets) controller.setControlsEnabled(checked)
            }
        }
        container.addView(controlsToggle)

        container.addView(sectionHeader("Policy Rejection Probes (ModStatus.INVALID_ARG)"))
        val probes = PolicyProbe.entries
        for (start in probes.indices step 2) {
            val end = minOf(start + 2, probes.size)
            container.addView(buttonRow(probes.subList(start, end).map { probe ->
                Button(this).apply {
                    tag = "probe_${probe.tagKey}"
                    text = probe.label
                    setOnClickListener { controller.runPolicyProbe(probe) }
                }
            }))
        }

        container.addView(sectionHeader("Policy Bounds Clamping Probes"))
        val clampProbes = ClampProbe.entries
        for (start in clampProbes.indices step 2) {
            val end = minOf(start + 2, clampProbes.size)
            container.addView(buttonRow(clampProbes.subList(start, end).map { probe ->
                Button(this).apply {
                    tag = "clamp_${probe.tagKey}"
                    text = probe.label
                    setOnClickListener { controller.runClampProbe(probe) }
                }
            }))
        }

        container.addView(sectionHeader("Live Status"))
        statusReadoutView = TextView(this).apply {
            tag = TAG_STATUS_READOUT
            typeface = Typeface.MONOSPACE
            textSize = 12f
        }
        container.addView(statusReadoutView)

        container.addView(sectionHeader("Event & Operation Log"))
        container.addView(buttonRow(listOf(
            Button(this).apply {
                tag = TAG_BTN_CLEAR_LOG
                text = "Clear Log"
                setOnClickListener { controller.clearLog() }
            },
        )))
        logView = TextView(this).apply {
            tag = TAG_EVENT_LOG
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

    private fun buttonRow(buttons: List<Button>): View {
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
        }
        val padH = dp(10)
        val padV = dp(6)
        val gap = dp(6)
        for ((idx, btn) in buttons.withIndex()) {
            btn.isAllCaps = false
            btn.minWidth = 0
            btn.minimumWidth = 0
            btn.setPadding(padH, padV, padH, padV)
            btn.layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply {
                if (idx < buttons.lastIndex) {
                    marginEnd = gap
                }
            }
            row.addView(btn)
        }
        return HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            addView(
                row,
                ViewGroup.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                ),
            )
        }
    }

    private fun renderState() {
        syncingWidgets = true
        try {
            if (mutedToggle.isChecked != controller.muted) mutedToggle.isChecked = controller.muted
            if (loopingToggle.isChecked != controller.looping) loopingToggle.isChecked = controller.looping
            if (bgAudioToggle.isChecked != controller.allowBackgroundAudio) {
                bgAudioToggle.isChecked = controller.allowBackgroundAudio
            }
            if (controlsToggle.isChecked != controller.controlsEnabled) {
                controlsToggle.isChecked = controller.controlsEnabled
            }
        } finally {
            syncingWidgets = false
        }

        val stageW = stageContainer.width.takeIf { it > 0 } ?: 400
        val stageH = stageContainer.height.takeIf { it > 0 } ?: 220
        val (surfW, surfH) = controller.computedSurfaceSize(stageW, stageH)
        surfaceSizeReadout.text = String.format(
            Locale.US,
            "Surface: mode=%s | controls=%s | stage=%dx%d -> surface=%dx%d",
            Presets.resizeModeLabel(controller.resizeMode),
            controller.controlsEnabled,
            stageW,
            stageH,
            surfW,
            surfH,
        )

        val snap = controller.snapshot
        val caps = controller.capabilities
        val lines = ArrayList<String>()
        lines.add(
            "Driver: ${controller.driverMode.label} | " +
                "Session: ${if (controller.activeSessionId > 0) "#${controller.activeSessionId}" else "<none>"} | " +
                "Ops: ${controller.operationCount} | Events: ${controller.eventCount}"
        )
        lines.add("Source: ${controller.sourceUri.ifEmpty { "<idle>" }}")
        if (snap != null) {
            lines.add(
                String.format(
                    Locale.US,
                    "State: %s | pos=%dms / dur=%dms | buf=%dms | %dx%d",
                    snap.state,
                    snap.positionMs,
                    snap.durationMs,
                    snap.bufferedMs,
                    snap.videoWidth,
                    snap.videoHeight,
                )
            )
            lines.add(
                String.format(
                    Locale.US,
                    "Audio: vol=%.2f muted=%s loop=%s bgAudio=%s | rate=%.4fx",
                    snap.volume,
                    snap.muted,
                    snap.looping,
                    snap.allowBackgroundAudio,
                    snap.playbackRate,
                )
            )
        } else {
            lines.add("State: <no active session>")
        }
        if (caps != null) {
            lines.add(
                "Caps: supported=${caps.supported} hwDecode=${caps.supportsHardwareDecode} " +
                    "extTex=${caps.supportsExternalTexture} rateCtrl=${caps.supportsRateControl} pip=${caps.supportsPip}"
            )
        }
        lines.add("Last Event: ${controller.lastEvent}")
        lines.add("Last Op: ${controller.lastOperation}")
        controller.lastError?.let { err ->
            val statusStr = controller.lastErrorStatus?.let { " (status=$it)" } ?: ""
            lines.add("Error$statusStr: $err")
        }
        statusReadoutView.text = lines.joinToString("\n")

        val entries = controller.logEntries
        logView.text = if (entries.isEmpty()) {
            "No video events yet."
        } else {
            entries.joinToString("\n")
        }
    }

    private fun dp(value: Int): Int =
        (value * resources.displayMetrics.density).toInt()

    companion object {
        const val TAG_POLICY_SUMMARY = "policy_summary"
        const val TAG_VIDEO_STAGE = "video_stage"
        const val TAG_SURFACE_SIZE_READOUT = "surface_size_readout"
        const val TAG_BTN_CREATE_SESSION = "btn_create_session"
        const val TAG_BTN_CLOSE_SESSION = "btn_close_session"
        const val TAG_BTN_CAPABILITIES = "btn_capabilities"
        const val TAG_INPUT_SOURCE = "input_source"
        const val TAG_BTN_SET_SOURCE = "btn_set_source"
        const val TAG_BTN_REFRESH_STATUS = "btn_refresh_status"
        const val TAG_BTN_PLAY = "btn_play"
        const val TAG_BTN_PAUSE = "btn_pause"
        const val TAG_BTN_SEEK_DEMO = "btn_seek_demo"
        const val TAG_INPUT_SEEK_MS = "input_seek_ms"
        const val TAG_BTN_SEEK_CUSTOM = "btn_seek_custom"
        const val TAG_TOGGLE_MUTED = "toggle_muted"
        const val TAG_TOGGLE_LOOPING = "toggle_looping"
        const val TAG_TOGGLE_BG_AUDIO = "toggle_bg_audio"
        const val TAG_TOGGLE_CONTROLS = "toggle_controls"
        const val TAG_STATUS_READOUT = "status_readout"
        const val TAG_BTN_CLEAR_LOG = "btn_clear_log"
        const val TAG_EVENT_LOG = "event_log"

        private const val STATE_DRIVER_MODE = "nv.video.driver_mode"
        private const val STATE_ACTIVE_SOURCE_URI = "nv.video.active_source_uri"
        private const val STATE_DRAFT_SOURCE_URI = "nv.video.draft_source_uri"
        private const val STATE_HAS_ACTIVE_SESSION = "nv.video.has_active_session"
        private const val STATE_SEEK_INPUT = "nv.video.seek_input"
        private const val STATE_RESIZE_MODE = "nv.video.resize_mode"
        private const val STATE_CONTROLS_ENABLED = "nv.video.controls_enabled"
        private const val STATE_VOLUME = "nv.video.volume"
        private const val STATE_MUTED = "nv.video.muted"
        private const val STATE_LOOPING = "nv.video.looping"
        private const val STATE_PLAYBACK_RATE = "nv.video.playback_rate"
        private const val STATE_ALLOW_BG_AUDIO = "nv.video.allow_bg_audio"
    }
}
