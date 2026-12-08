package io.github.nativeview.filesystem.showcase

import android.app.Activity
import android.content.Intent
import android.graphics.Typeface
import android.os.Bundle
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import io.github.nativeview.filesystem.AndroidFilesystemHost
import io.github.nativeview.hybrid.StandardPathKind

/**
 * Pure Android SDK (`android.app.Activity`) showcase for [AndroidFilesystemHost]: standard app
 * directory resolution, app-private sandboxed file operations, Storage Access Framework picker
 * intents with `onActivityResult` forwarding, validation probes, and a bounded operation log.
 */
class ShowcaseActivity : Activity() {
    internal lateinit var pickerDelegate: ActivityPickerDelegate
        private set
    internal lateinit var host: AndroidFilesystemHost
        private set
    internal lateinit var model: ShowcaseModel
        private set

    internal lateinit var statusView: TextView
        private set
    internal lateinit var errorView: TextView
        private set
    internal lateinit var directoriesView: TextView
        private set
    internal lateinit var pathInput: EditText
        private set
    internal lateinit var contentInput: EditText
        private set
    internal lateinit var readbackView: TextView
        private set
    internal lateinit var listingView: TextView
        private set
    internal lateinit var saveNameInput: EditText
        private set
    internal lateinit var pickerResultView: TextView
        private set
    internal lateinit var logView: TextView
        private set

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        pickerDelegate = ActivityPickerDelegate(this)
        host = AndroidFilesystemHost(context = this, pickerDelegate = pickerDelegate)
        model = ShowcaseModel(host)

        setContentView(buildUi())

        model.queryAllDirectories()
        model.refreshSandboxListing()
        render()
    }

    @Suppress("DEPRECATION")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (pickerDelegate.onActivityResult(requestCode, resultCode, data)) {
            render()
        }
    }

    override fun onDestroy() {
        host.attachPicker(null)
        pickerDelegate.clearCallbacks()
        super.onDestroy()
    }

    private fun buildUi(): ScrollView {
        val scroll = ScrollView(this)
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val pad = dp(16)
            setPadding(pad, pad, pad, pad)
        }

        root.addView(sectionTitle("Filesystem Android Showcase", 20f))

        statusView = TextView(this).apply {
            tag = TAG_STATUS
            setPadding(0, dp(4), 0, dp(2))
        }
        root.addView(statusView)

        errorView = TextView(this).apply {
            tag = TAG_ERROR
            setPadding(0, 0, 0, dp(8))
        }
        root.addView(errorView)

        // 1. Standard Directories
        root.addView(sectionTitle("1. Standard Directories (AndroidFilesystemHost)", 16f))
        root.addView(buttonRow(
            listOf("Query All" to TAG_BTN_QUERY_ALL) +
                StandardPathKind.entries.map { it.name to "btn_dir_${it.name.lowercase()}" },
        ) { tag ->
            if (tag == TAG_BTN_QUERY_ALL) {
                model.queryAllDirectories()
            } else {
                val kind = StandardPathKind.entries.first { "btn_dir_${it.name.lowercase()}" == tag }
                model.queryDirectory(kind)
            }
            render()
        })
        directoriesView = monospaceBlock(TAG_DIRECTORIES)
        root.addView(directoriesView)

        // 2. App-Private Sandbox Storage
        root.addView(sectionTitle("2. Sandboxed File Operations", 16f))
        pathInput = EditText(this).apply {
            tag = TAG_INPUT_PATH
            hint = "Relative path (e.g. notes/demo.txt)"
            setText("notes/demo.txt")
        }
        root.addView(pathInput)

        contentInput = EditText(this).apply {
            tag = TAG_INPUT_CONTENT
            hint = "File contents"
            setText("Hello from AndroidFilesystemHost")
        }
        root.addView(contentInput)

        root.addView(buttonRow(
            listOf(
                "Write Text" to TAG_BTN_WRITE_TEXT,
                "Write Bytes" to TAG_BTN_WRITE_BYTES,
                "Read" to TAG_BTN_READ,
                "Exists" to TAG_BTN_EXISTS,
                "List" to TAG_BTN_LIST,
                "Delete" to TAG_BTN_DELETE,
            ),
        ) { tag ->
            val relPath = pathInput.text.toString()
            when (tag) {
                TAG_BTN_WRITE_TEXT -> model.writeTextFile(relPath, contentInput.text.toString())
                TAG_BTN_WRITE_BYTES -> model.writeBinarySample(relPath)
                TAG_BTN_READ -> model.readFile(relPath)
                TAG_BTN_EXISTS -> model.checkExists(relPath)
                TAG_BTN_LIST -> model.refreshSandboxListing()
                TAG_BTN_DELETE -> model.deleteFile(relPath)
            }
            render()
        })

        readbackView = monospaceBlock(TAG_READBACK)
        root.addView(readbackView)
        listingView = monospaceBlock(TAG_LISTING)
        root.addView(listingView)

        // 3. Storage Access Framework Pickers
        root.addView(sectionTitle("3. SAF Pickers & Save Dialog", 16f))
        saveNameInput = EditText(this).apply {
            tag = TAG_INPUT_SAVE_NAME
            hint = "Suggested save filename"
            setText("showcase-export.txt")
        }
        root.addView(saveNameInput)

        root.addView(buttonRow(
            listOf(
                "Open File" to TAG_BTN_OPEN_SINGLE,
                "Open Multiple" to TAG_BTN_OPEN_MULTI,
                "Open Folder" to TAG_BTN_OPEN_TREE,
                "Save File" to TAG_BTN_SAVE_FILE,
                "Cancel" to TAG_BTN_CANCEL_PICKER,
            ),
        ) { tag ->
            when (tag) {
                TAG_BTN_OPEN_SINGLE -> model.launchPickSingle { render() }
                TAG_BTN_OPEN_MULTI -> model.launchPickMultiple { render() }
                TAG_BTN_OPEN_TREE -> model.launchPickDirectory { render() }
                TAG_BTN_SAVE_FILE -> model.launchSaveFile(saveNameInput.text.toString()) { render() }
                TAG_BTN_CANCEL_PICKER -> model.cancelPendingPicker()
            }
            render()
        })

        pickerResultView = monospaceBlock(TAG_PICKER_RESULT)
        root.addView(pickerResultView)

        // 4. Validation Probes
        root.addView(sectionTitle("4. Validation Probes (Expect INVALID_ARG)", 16f))
        root.addView(buttonRow(
            ValidationProbe.entries.map { it.label to "btn_probe_${it.name.lowercase()}" },
        ) { tag ->
            val probe = ValidationProbe.entries.first { "btn_probe_${it.name.lowercase()}" == tag }
            model.runValidationProbe(probe)
            render()
        })

        // 5. Operation Log
        root.addView(sectionTitle("5. Operation Log", 16f))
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
        if (isDestroyed || isFinishing) return
        statusView.text = "Status: ${model.statusText}"
        errorView.text = model.lastError?.let { "Error: $it" } ?: "Error: none"

        val dirsText = StandardPathKind.entries.joinToString("\n") { kind ->
            val value = model.directories[kind] ?: "(not queried)"
            "${kind.name}: $value"
        }
        directoriesView.text = dirsText

        val existsLabel = model.lastExistsResult?.toString() ?: "n/a"
        readbackView.text = "Exists: $existsLabel\nReadback: ${model.lastReadback}"

        val entries = model.sandboxListing
        listingView.text = if (entries.isEmpty()) {
            "Sandbox entries (0): (empty)"
        } else {
            val lines = entries.joinToString("\n") { e ->
                if (e.isDirectory) "  [dir]  ${e.relativePath}" else "  [file] ${e.relativePath} (${e.sizeBytes} B)"
            }
            "Sandbox entries (${entries.size}):\n$lines"
        }

        val pendingLabel = model.pendingRequestId?.let { " (pending #$it)" } ?: ""
        pickerResultView.text = "${model.lastPickerSummary}$pendingLabel"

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
        const val TAG_STATUS = "fs_status"
        const val TAG_ERROR = "fs_error"
        const val TAG_DIRECTORIES = "fs_directories"
        const val TAG_INPUT_PATH = "fs_input_path"
        const val TAG_INPUT_CONTENT = "fs_input_content"
        const val TAG_READBACK = "fs_readback"
        const val TAG_LISTING = "fs_listing"
        const val TAG_INPUT_SAVE_NAME = "fs_input_save_name"
        const val TAG_PICKER_RESULT = "fs_picker_result"
        const val TAG_LOG = "fs_log"

        const val TAG_BTN_QUERY_ALL = "btn_query_all"
        const val TAG_BTN_WRITE_TEXT = "btn_write_text"
        const val TAG_BTN_WRITE_BYTES = "btn_write_bytes"
        const val TAG_BTN_READ = "btn_read"
        const val TAG_BTN_EXISTS = "btn_exists"
        const val TAG_BTN_LIST = "btn_list"
        const val TAG_BTN_DELETE = "btn_delete"
        const val TAG_BTN_OPEN_SINGLE = "btn_open_single"
        const val TAG_BTN_OPEN_MULTI = "btn_open_multi"
        const val TAG_BTN_OPEN_TREE = "btn_open_tree"
        const val TAG_BTN_SAVE_FILE = "btn_save_file"
        const val TAG_BTN_CANCEL_PICKER = "btn_cancel_picker"
        const val TAG_BTN_CLEAR_LOG = "btn_clear_log"
    }
}
