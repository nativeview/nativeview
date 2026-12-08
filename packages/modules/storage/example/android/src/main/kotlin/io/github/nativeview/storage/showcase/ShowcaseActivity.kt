package io.github.nativeview.storage.showcase

import android.app.Activity
import android.graphics.Typeface
import android.os.Bundle
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import io.github.nativeview.storage.StorageCodec

/**
 * Standalone Android SDK (`android.app.Activity`) showcase for `AndroidStorageHost`:
 * real `SharedPreferences` persistence, preset UTF-8/binary keys, atomic batch seed,
 * custom CRUD, prefix enumeration, namespace isolation, host reopen reload, validation probes,
 * and a bounded event log.
 */
class ShowcaseActivity : Activity() {
    internal lateinit var model: ShowcaseModel
        private set

    internal lateinit var summaryView: TextView
        private set
    internal lateinit var statusView: TextView
        private set
    internal lateinit var errorView: TextView
        private set
    internal lateinit var namespaceInput: EditText
        private set
    internal lateinit var keyInput: EditText
        private set
    internal lateinit var valueInput: EditText
        private set
    internal lateinit var prefixInput: EditText
        private set
    internal lateinit var readbackView: TextView
        private set
    internal lateinit var entriesView: TextView
        private set
    internal lateinit var logView: TextView
        private set

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val rawPrefsName = try {
            intent?.getStringExtra(EXTRA_PREFS_NAME)
        } catch (_: RuntimeException) {
            null
        }
        val prefsName = rawPrefsName
            ?.takeIf { StorageCodec.isValidPrefsName(it) }
            ?: ShowcaseModel.DEFAULT_PREFS_NAME
        model = ShowcaseModel(this, prefsName = prefsName)

        setContentView(buildUi())
        namespaceInput.setText(model.namespace)
        keyInput.setText(ShowcasePresets.KEY_THEME_PREF)
        valueInput.setText(ShowcasePresets.THEME_PREF_CYCLE[0])
        render()
    }

    override fun onDestroy() {
        if (!isChangingConfigurations && ::valueInput.isInitialized) {
            valueInput.text.clear()
        }
        super.onDestroy()
    }

    private fun buildUi(): ScrollView {
        val scroll = ScrollView(this)
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val pad = dp(16)
            setPadding(pad, pad, pad, pad)
        }

        root.addView(sectionTitle("NativeView Storage — Android Showcase", 20f))

        summaryView = TextView(this).apply {
            tag = TAG_SUMMARY
            setPadding(0, dp(4), 0, dp(2))
        }
        root.addView(summaryView)

        statusView = TextView(this).apply {
            tag = TAG_STATUS
            setPadding(0, dp(2), 0, dp(2))
        }
        root.addView(statusView)

        errorView = TextView(this).apply {
            tag = TAG_ERROR
            setPadding(0, 0, 0, dp(8))
        }
        root.addView(errorView)

        // 1. Namespace & Presets
        root.addView(sectionTitle("1. Namespace Scope & Preset Keys", 16f))
        namespaceInput = EditText(this).apply {
            tag = TAG_INPUT_NAMESPACE
            hint = "Namespace (e.g. showcase_kv)"
        }
        root.addView(namespaceInput)

        root.addView(buttonRow(
            listOf(
                "Use Namespace" to TAG_BTN_APPLY_NS,
                ShowcasePresets.DEFAULT_NAMESPACE to TAG_BTN_NS_DEFAULT,
                ShowcasePresets.SECONDARY_NAMESPACE to TAG_BTN_NS_SECONDARY,
                "Reload" to TAG_BTN_RELOAD,
                "Reopen Host" to TAG_BTN_REOPEN,
            ),
        ) { tag ->
            when (tag) {
                TAG_BTN_APPLY_NS -> model.switchNamespace(namespaceInput.text.toString())
                TAG_BTN_NS_DEFAULT -> {
                    namespaceInput.setText(ShowcasePresets.DEFAULT_NAMESPACE)
                    model.switchNamespace(ShowcasePresets.DEFAULT_NAMESPACE)
                }
                TAG_BTN_NS_SECONDARY -> {
                    namespaceInput.setText(ShowcasePresets.SECONDARY_NAMESPACE)
                    model.switchNamespace(ShowcasePresets.SECONDARY_NAMESPACE)
                }
                TAG_BTN_RELOAD -> model.reload("Reloaded")
                TAG_BTN_REOPEN -> model.reopenHost()
            }
            render()
        })

        root.addView(buttonRow(
            listOf(
                "Save theme_pref" to TAG_BTN_SAVE_THEME,
                "Save draft_note" to TAG_BTN_SAVE_DRAFT,
                "Inc counter_bytes" to TAG_BTN_INC_COUNTER,
                "Atomic Batch Seed" to TAG_BTN_BATCH_SEED,
                "Clear Namespace" to TAG_BTN_CLEAR_NS,
            ),
        ) { tag ->
            when (tag) {
                TAG_BTN_SAVE_THEME -> model.saveThemePref()
                TAG_BTN_SAVE_DRAFT -> model.saveDraftNote()
                TAG_BTN_INC_COUNTER -> model.incrementCounter()
                TAG_BTN_BATCH_SEED -> model.batchSeed()
                TAG_BTN_CLEAR_NS -> model.clearNamespace()
            }
            render()
        })

        // 2. Custom Key / Value CRUD
        root.addView(sectionTitle("2. Key / Value Operations (AndroidStorageHost)", 16f))
        keyInput = EditText(this).apply {
            tag = TAG_INPUT_KEY
            hint = "Key identifier"
        }
        root.addView(keyInput)

        valueInput = EditText(this).apply {
            tag = TAG_INPUT_VALUE
            hint = "UTF-8 Value payload"
        }
        root.addView(valueInput)

        root.addView(buttonRow(
            listOf(
                "Put UTF-8" to TAG_BTN_PUT,
                "Put Binary (0x00)" to TAG_BTN_PUT_BINARY,
                "Get" to TAG_BTN_GET,
                "Delete" to TAG_BTN_DELETE,
            ),
        ) { tag ->
            val key = keyInput.text.toString()
            when (tag) {
                TAG_BTN_PUT -> model.putUtf8(key, valueInput.text.toString())
                TAG_BTN_PUT_BINARY -> model.putBinarySample(key)
                TAG_BTN_GET -> model.getValue(key)
                TAG_BTN_DELETE -> model.deleteKey(key)
            }
            render()
        })

        readbackView = monospaceBlock(TAG_READBACK)
        root.addView(readbackView)

        // 3. Prefix Filter & Stored Entries
        root.addView(sectionTitle("3. Prefix Enumeration & Entries", 16f))
        prefixInput = EditText(this).apply {
            tag = TAG_INPUT_PREFIX
            hint = "Optional key prefix filter"
        }
        root.addView(prefixInput)

        root.addView(buttonRow(
            listOf(
                "Apply Prefix" to TAG_BTN_APPLY_PREFIX,
                "Reset Prefix" to TAG_BTN_RESET_PREFIX,
            ),
        ) { tag ->
            when (tag) {
                TAG_BTN_APPLY_PREFIX -> model.applyPrefixFilter(prefixInput.text.toString())
                TAG_BTN_RESET_PREFIX -> {
                    prefixInput.setText("")
                    model.applyPrefixFilter("")
                }
            }
            render()
        })

        entriesView = monospaceBlock(TAG_ENTRIES)
        root.addView(entriesView)

        // 4. Validation Probes
        root.addView(sectionTitle("4. Validation Probes (ModStatus.INVALID_ARG)", 16f))
        root.addView(buttonRow(
            ValidationProbe.entries.map { it.label to "btn_probe_${it.name.lowercase()}" },
        ) { tag ->
            val probe = ValidationProbe.entries.first { "btn_probe_${it.name.lowercase()}" == tag }
            model.runValidationProbe(probe)
            render()
        })

        // 5. Event Log
        root.addView(sectionTitle("5. Event Log", 16f))
        val clearBtn = Button(this).apply {
            tag = TAG_BTN_CLEAR_LOG
            text = "Clear Log"
            setOnClickListener {
                model.clearLogs()
                render()
            }
        }
        root.addView(clearBtn)

        logView = monospaceBlock(TAG_LOG)
        root.addView(logView)

        scroll.addView(root)
        return scroll
    }

    internal fun render() {
        summaryView.text =
            "Namespace: ${model.namespace} | Keys: ${model.keyCount} | Counter: ${model.counterValue} | Prefs: ${model.prefsName}"
        statusView.text = "${model.statusText} (Last Op: ${model.lastOp})"
        errorView.text = model.lastError?.let { "Error: $it" } ?: "Error: none"

        readbackView.text = buildString {
            append("Last Read: ").append(model.formattedLastRead()).append('\n')
            append("theme_pref: ").append(model.themePref ?: "(absent)").append('\n')
            append("draft_note: ").append(model.draftNote ?: "(absent)").append('\n')
            append("counter_bytes: ").append(
                model.counterRaw?.let { "${model.counterValue} [${ShowcasePresets.formatHex(it)}]" } ?: "(absent)",
            )
        }

        val currentEntries = model.entries
        entriesView.text = if (currentEntries.isEmpty()) {
            "(no matching entries in '${model.namespace}')"
        } else {
            currentEntries.joinToString("\n") { row -> "${row.keyText} = ${row.displayValue}" }
        }

        val logs = model.logs
        logView.text = if (logs.isEmpty()) {
            "(log empty)"
        } else {
            logs.joinToString("\n") { entry ->
                val prefix = if (entry.isError) "[ERR]" else "[OK]"
                "#${entry.id} $prefix ${entry.message}"
            }
        }
    }

    private fun sectionTitle(text: String, sizeSp: Float): TextView = TextView(this).apply {
        this.text = text
        textSize = sizeSp
        setTypeface(typeface, Typeface.BOLD)
        setPadding(0, dp(12), 0, dp(4))
    }

    private fun monospaceBlock(viewTag: String): TextView = TextView(this).apply {
        tag = viewTag
        typeface = Typeface.MONOSPACE
        textSize = 12f
        setPadding(dp(8), dp(6), dp(8), dp(6))
    }

    private fun buttonRow(
        buttons: List<Pair<String, String>>,
        onClick: (String) -> Unit,
    ): HorizontalScrollView {
        val hScroll = HorizontalScrollView(this).apply {
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            )
        }
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
        }
        for ((label, viewTag) in buttons) {
            val btn = Button(this).apply {
                text = label
                tag = viewTag
                setOnClickListener { onClick(viewTag) }
            }
            row.addView(btn)
        }
        hScroll.addView(row)
        return hScroll
    }

    private fun dp(value: Int): Int = Math.round(value * resources.displayMetrics.density)

    companion object {
        const val EXTRA_PREFS_NAME = "io.github.nativeview.storage.showcase.PREFS_NAME"

        const val TAG_SUMMARY = "st_summary"
        const val TAG_STATUS = "st_status"
        const val TAG_ERROR = "st_error"
        const val TAG_INPUT_NAMESPACE = "st_input_namespace"
        const val TAG_INPUT_KEY = "st_input_key"
        const val TAG_INPUT_VALUE = "st_input_value"
        const val TAG_INPUT_PREFIX = "st_input_prefix"
        const val TAG_READBACK = "st_readback"
        const val TAG_ENTRIES = "st_entries"
        const val TAG_LOG = "st_log"

        const val TAG_BTN_APPLY_NS = "btn_apply_ns"
        const val TAG_BTN_NS_DEFAULT = "btn_ns_default"
        const val TAG_BTN_NS_SECONDARY = "btn_ns_secondary"
        const val TAG_BTN_RELOAD = "btn_reload"
        const val TAG_BTN_REOPEN = "btn_reopen"
        const val TAG_BTN_SAVE_THEME = "btn_save_theme"
        const val TAG_BTN_SAVE_DRAFT = "btn_save_draft"
        const val TAG_BTN_INC_COUNTER = "btn_inc_counter"
        const val TAG_BTN_BATCH_SEED = "btn_batch_seed"
        const val TAG_BTN_CLEAR_NS = "btn_clear_ns"
        const val TAG_BTN_PUT = "btn_put"
        const val TAG_BTN_PUT_BINARY = "btn_put_binary"
        const val TAG_BTN_GET = "btn_get"
        const val TAG_BTN_DELETE = "btn_delete"
        const val TAG_BTN_APPLY_PREFIX = "btn_apply_prefix"
        const val TAG_BTN_RESET_PREFIX = "btn_reset_prefix"
        const val TAG_BTN_CLEAR_LOG = "btn_clear_log"
    }
}
