package io.github.nativeview.clipboard.example

import android.app.Activity
import android.graphics.Typeface
import android.os.Bundle
import android.view.View
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import io.github.nativeview.clipboard.AndroidClipboardHost
import io.github.nativeview.hybrid.ClipboardFormat

class MainActivity : Activity() {
    internal lateinit var host: AndroidClipboardHost
    internal lateinit var controller: ShowcaseController

    private lateinit var plainInput: EditText
    private lateinit var richPlainInput: EditText
    private lateinit var richHtmlInput: EditText
    private lateinit var filesInput: EditText
    private lateinit var formatProbeView: TextView
    private lateinit var statusReadoutView: TextView
    private lateinit var logView: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val appCtx = applicationContext
        host = AndroidClipboardHost(
            appCtx,
            fileUriProvider = { file -> ShowcaseFileProvider.uriForFile(appCtx, file) },
            stagingDir = ShowcaseFileProvider.stagingDir(appCtx),
        )
        controller = ShowcaseController(host, surfaceToken = ShowcaseController.DEFAULT_SURFACE_TOKEN)

        setContentView(buildUi())
        controller.onChanged = { renderState() }
        if (savedInstanceState != null) {
            restoreInstanceState(savedInstanceState)
        } else {
            controller.probeFormats()
        }
        renderState()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(STATE_PLAIN_INPUT, plainInput.text.toString())
        outState.putString(STATE_RICH_PLAIN_INPUT, richPlainInput.text.toString())
        outState.putString(STATE_RICH_HTML_INPUT, richHtmlInput.text.toString())
        outState.putString(STATE_FILES_INPUT, filesInput.text.toString())
        outState.putInt(STATE_OP_COUNT, controller.operationCount)
        outState.putString(STATE_LAST_OP, controller.lastOperation)
        outState.putString(STATE_LAST_ERROR, controller.lastError)
        val status = controller.lastErrorStatus
        if (status != null) {
            outState.putInt(STATE_LAST_ERROR_STATUS, status)
        }
        outState.putStringArrayList(STATE_LOGS, ArrayList(controller.logEntries))
    }

    override fun onDestroy() {
        controller.onChanged = null
        super.onDestroy()
    }

    private fun restoreInstanceState(saved: Bundle) {
        saved.getString(STATE_PLAIN_INPUT)?.let { plainInput.setText(it) }
        saved.getString(STATE_RICH_PLAIN_INPUT)?.let { richPlainInput.setText(it) }
        saved.getString(STATE_RICH_HTML_INPUT)?.let { richHtmlInput.setText(it) }
        saved.getString(STATE_FILES_INPUT)?.let { filesInput.setText(it) }
        val status = if (saved.containsKey(STATE_LAST_ERROR_STATUS)) {
            saved.getInt(STATE_LAST_ERROR_STATUS)
        } else {
            null
        }
        controller.restoreUiState(
            operationCount = saved.getInt(STATE_OP_COUNT, 0),
            lastOperation = saved.getString(STATE_LAST_OP, "Ready"),
            lastError = saved.getString(STATE_LAST_ERROR),
            lastErrorStatus = status,
            savedLogs = saved.getStringArrayList(STATE_LOGS) ?: emptyList(),
        )
    }

    private fun buildUi(): View {
        val pad = dp(16)
        val container = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
        }

        container.addView(TextView(this).apply {
            text = "NativeView Clipboard (Android)"
            textSize = 20f
            setTypeface(null, Typeface.BOLD)
        })

        container.addView(TextView(this).apply {
            tag = TAG_POLICY_SUMMARY
            text = "Host: AndroidClipboardHost (ClipboardManager)\n${Payloads.policySummary()}"
            textSize = 12f
            setPadding(0, dp(4), 0, dp(8))
        })

        formatProbeView = TextView(this).apply {
            tag = TAG_FORMAT_PROBE
            typeface = Typeface.MONOSPACE
            textSize = 12f
            setPadding(0, 0, 0, dp(8))
        }
        container.addView(formatProbeView)

        container.addView(buttonRow(listOf(
            Button(this).apply {
                tag = TAG_BTN_PROBE_FORMATS
                text = "Probe Formats"
                setOnClickListener { controller.probeFormats() }
            },
            Button(this).apply {
                tag = TAG_BTN_CLEAR
                text = "Clear Clipboard"
                setOnClickListener { controller.clearClipboard() }
            },
            Button(this).apply {
                tag = TAG_BTN_CLEAR_LOG
                text = "Clear Log"
                setOnClickListener { controller.clearLog() }
            },
        )))

        container.addView(sectionHeader("Plain Text"))
        plainInput = EditText(this).apply {
            tag = TAG_INPUT_PLAIN
            setText("Hello from NativeView Android!")
        }
        container.addView(plainInput)
        container.addView(buttonRow(listOf(
            Button(this).apply {
                tag = TAG_BTN_WRITE_TEXT
                text = "Write Text"
                setOnClickListener { controller.writePlainText(plainInput.text.toString()) }
            },
            Button(this).apply {
                tag = TAG_BTN_READ_TEXT
                text = "Read Text"
                setOnClickListener { controller.readPlainText() }
            },
            Button(this).apply {
                tag = TAG_BTN_PRESET_UNICODE
                text = "Unicode Preset"
                setOnClickListener {
                    val preset = "Caf\u00e9 \u2022 \u65e5\u672c\u8a9e \u2022 NativeView"
                    plainInput.setText(preset)
                    controller.writePlainText(preset)
                }
            },
        )))

        container.addView(sectionHeader("Rich Text (Plain + HTML)"))
        richPlainInput = EditText(this).apply {
            tag = TAG_INPUT_RICH_PLAIN
            setText("NativeView Rich Summary")
        }
        richHtmlInput = EditText(this).apply {
            tag = TAG_INPUT_RICH_HTML
            setText("<strong>NativeView</strong> <em>Rich Summary</em>")
        }
        container.addView(richPlainInput)
        container.addView(richHtmlInput)
        container.addView(buttonRow(listOf(
            Button(this).apply {
                tag = TAG_BTN_WRITE_RICH
                text = "Write Rich"
                setOnClickListener {
                    controller.writeRich(
                        plain = richPlainInput.text.toString(),
                        html = richHtmlInput.text.toString(),
                    )
                }
            },
            Button(this).apply {
                tag = TAG_BTN_READ_RICH
                text = "Read Rich"
                setOnClickListener { controller.readRich() }
            },
        )))

        container.addView(sectionHeader("PNG Image (content:// via ShowcaseFileProvider)"))
        container.addView(buttonRow(listOf(
            Button(this).apply {
                tag = TAG_BTN_WRITE_PNG
                text = "Write Sample PNG"
                setOnClickListener { controller.writeSamplePng() }
            },
            Button(this).apply {
                tag = TAG_BTN_READ_PNG
                text = "Read PNG"
                setOnClickListener { controller.readPng() }
            },
        )))

        container.addView(sectionHeader("File URI List (one URI per line)"))
        val defaultUriPrefix =
            "content://${ShowcaseFileProvider.authority(applicationContext)}/${ShowcaseFileProvider.CACHE_SEGMENT}"
        filesInput = EditText(this).apply {
            tag = TAG_INPUT_FILES
            setText("$defaultUriPrefix/notes.txt\n$defaultUriPrefix/report.pdf")
        }
        container.addView(filesInput)
        container.addView(buttonRow(listOf(
            Button(this).apply {
                tag = TAG_BTN_WRITE_FILES
                text = "Write Files"
                setOnClickListener {
                    val uris = filesInput.text.toString()
                        .lineSequence()
                        .map { it.trim() }
                        .filter { it.isNotEmpty() }
                        .toList()
                    controller.writeFiles(uris)
                }
            },
            Button(this).apply {
                tag = TAG_BTN_READ_FILES
                text = "Read Files"
                setOnClickListener { controller.readFiles() }
            },
        )))

        container.addView(sectionHeader("Validation Error Probes (NvClipboardPolicy)"))
        val probes = ValidationProbe.entries
        for (start in probes.indices step 2) {
            val end = minOf(start + 2, probes.size)
            container.addView(buttonRow(probes.subList(start, end).map { probe ->
                Button(this).apply {
                    tag = "probe_${probe.tagKey}"
                    text = probe.label
                    setOnClickListener { controller.runValidationProbe(probe) }
                }
            }))
        }

        container.addView(sectionHeader("Live Status & Snapshot"))
        statusReadoutView = TextView(this).apply {
            tag = TAG_STATUS_READOUT
            typeface = Typeface.MONOSPACE
            textSize = 12f
        }
        container.addView(statusReadoutView)

        container.addView(sectionHeader("Operation Log"))
        logView = TextView(this).apply {
            tag = TAG_OPERATION_LOG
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

    private fun buttonRow(buttons: List<Button>): LinearLayout = LinearLayout(this).apply {
        orientation = LinearLayout.HORIZONTAL
        for (btn in buttons) {
            addView(btn)
        }
    }

    private fun renderState() {
        val fmtSummary = ClipboardFormat.entries.joinToString(" | ") { fmt ->
            val mark = if (controller.formatPresence[fmt] == true) "YES" else "no"
            "${fmt.name}:$mark"
        }
        formatProbeView.text = "hasText=${controller.hasText} | $fmtSummary"

        val lines = ArrayList<String>()
        lines.add("Ops: ${controller.operationCount} | Last: ${controller.lastOperation}")
        controller.lastError?.let { lines.add("Error: $it") }
        controller.lastPlainText?.let { lines.add("Plain: $it") }
        controller.lastRich?.let { rich ->
            lines.add("Rich.plain: ${rich.plainText ?: "<none>"}")
            lines.add("Rich.html: ${rich.html ?: "<none>"}")
            rich.rtf?.let { lines.add("Rich.rtf: $it") }
        }
        controller.lastPngBytes?.let { png ->
            lines.add("PNG: ${png.size} bytes")
        }
        controller.lastFiles?.let { files ->
            lines.add("Files (${files.size}): ${files.joinToString(", ")}")
        }
        statusReadoutView.text = lines.joinToString("\n")

        val entries = controller.logEntries
        logView.text = if (entries.isEmpty()) {
            "No clipboard operations yet."
        } else {
            entries.joinToString("\n")
        }
    }

    private fun dp(value: Int): Int =
        (value * resources.displayMetrics.density).toInt()

    companion object {
        private const val STATE_PLAIN_INPUT = "state_plain_input"
        private const val STATE_RICH_PLAIN_INPUT = "state_rich_plain_input"
        private const val STATE_RICH_HTML_INPUT = "state_rich_html_input"
        private const val STATE_FILES_INPUT = "state_files_input"
        private const val STATE_OP_COUNT = "state_op_count"
        private const val STATE_LAST_OP = "state_last_op"
        private const val STATE_LAST_ERROR = "state_last_error"
        private const val STATE_LAST_ERROR_STATUS = "state_last_error_status"
        private const val STATE_LOGS = "state_logs"

        const val TAG_POLICY_SUMMARY = "policy_summary"
        const val TAG_FORMAT_PROBE = "format_probe"
        const val TAG_BTN_PROBE_FORMATS = "btn_probe_formats"
        const val TAG_BTN_CLEAR = "btn_clear"
        const val TAG_BTN_CLEAR_LOG = "btn_clear_log"
        const val TAG_INPUT_PLAIN = "input_plain"
        const val TAG_BTN_WRITE_TEXT = "btn_write_text"
        const val TAG_BTN_READ_TEXT = "btn_read_text"
        const val TAG_BTN_PRESET_UNICODE = "btn_preset_unicode"
        const val TAG_INPUT_RICH_PLAIN = "input_rich_plain"
        const val TAG_INPUT_RICH_HTML = "input_rich_html"
        const val TAG_BTN_WRITE_RICH = "btn_write_rich"
        const val TAG_BTN_READ_RICH = "btn_read_rich"
        const val TAG_BTN_WRITE_PNG = "btn_write_png"
        const val TAG_BTN_READ_PNG = "btn_read_png"
        const val TAG_INPUT_FILES = "input_files"
        const val TAG_BTN_WRITE_FILES = "btn_write_files"
        const val TAG_BTN_READ_FILES = "btn_read_files"
        const val TAG_STATUS_READOUT = "status_readout"
        const val TAG_OPERATION_LOG = "operation_log"
    }
}
