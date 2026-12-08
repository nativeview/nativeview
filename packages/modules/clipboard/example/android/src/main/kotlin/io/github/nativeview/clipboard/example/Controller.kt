package io.github.nativeview.clipboard.example

import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ClipboardFormat
import io.github.nativeview.hybrid.HybridClipboardHost
import io.github.nativeview.hybrid.NvClipboardPolicy
import io.github.nativeview.hybrid.RichClipboardPayload

class ShowcaseController(
    private val host: HybridClipboardHost,
    private val surfaceToken: Long = DEFAULT_SURFACE_TOKEN,
) {
    var hasText: Boolean = false
        private set

    var formatPresence: Map<ClipboardFormat, Boolean> =
        ClipboardFormat.entries.associateWith { false }
        private set

    var lastPlainText: String? = null
        private set

    var lastRich: RichClipboardPayload? = null
        private set

    var lastPngBytes: ByteArray? = null
        private set

    var lastFiles: List<String>? = null
        private set

    var lastOperation: String = "Ready"
        private set

    var lastError: String? = null
        private set

    var lastErrorStatus: Int? = null
        private set

    var operationCount: Int = 0
        private set

    private val history = ArrayDeque<String>(MAX_HISTORY)
    val logEntries: List<String>
        get() = history.toList()

    private var nextLogId: Int = 1

    var onChanged: (() -> Unit)? = null

    fun writePlainText(text: String) {
        try {
            host.writeText(surfaceToken, text)
            clearError()
            lastPlainText = text
            lastRich = null
            lastPngBytes = null
            lastFiles = null
            operationCount += 1
            record("Wrote plain text (${text.toByteArray(Charsets.UTF_8).size} B)")
            probeFormatsInternal()
        } catch (e: WireCodec.DirectException) {
            recordFailure("Write Plain Text Rejected", e)
        } catch (e: Exception) {
            recordFailure("Write Plain Text Rejected", e)
        }
        notifyChanged()
    }

    fun readPlainText() {
        try {
            val text = host.readText(surfaceToken)
            lastPlainText = text
            clearError()
            operationCount += 1
            val msg = if (text == null) {
                "Read plain text (empty)"
            } else {
                "Read plain text (${text.toByteArray(Charsets.UTF_8).size} B): $text"
            }
            record(msg)
            probeFormatsInternal()
        } catch (e: WireCodec.DirectException) {
            recordFailure("Read Plain Text Failed", e)
        } catch (e: Exception) {
            recordFailure("Read Plain Text Failed", e)
        }
        notifyChanged()
    }

    fun writeRich(plain: String?, html: String?, rtf: String? = null) {
        val payload = RichClipboardPayload(
            plainText = plain?.takeIf { it.isNotEmpty() },
            html = html?.takeIf { it.isNotEmpty() },
            rtf = rtf?.takeIf { it.isNotEmpty() },
        )
        writeRichPayload(payload)
    }

    fun writeRichPayload(payload: RichClipboardPayload) {
        try {
            host.writeRich(surfaceToken, payload)
            clearError()
            lastRich = payload
            lastPlainText = payload.plainText
            lastPngBytes = null
            lastFiles = null
            operationCount += 1
            record("Wrote rich payload (plain=${payload.plainText != null}, html=${payload.html != null}, rtf=${payload.rtf != null})")
            probeFormatsInternal()
        } catch (e: WireCodec.DirectException) {
            recordFailure("Write Rich Payload Rejected", e)
        } catch (e: Exception) {
            recordFailure("Write Rich Payload Rejected", e)
        }
        notifyChanged()
    }

    fun readRich() {
        try {
            val rich = host.readRich(surfaceToken)
            lastRich = rich
            lastPlainText = rich?.plainText
            clearError()
            operationCount += 1
            val msg = if (rich == null) {
                "Read rich payload (empty)"
            } else {
                "Read rich (plain=${rich.plainText != null}, html=${rich.html != null}, rtf=${rich.rtf != null})"
            }
            record(msg)
            probeFormatsInternal()
        } catch (e: WireCodec.DirectException) {
            recordFailure("Read Rich Payload Failed", e)
        } catch (e: Exception) {
            recordFailure("Read Rich Payload Failed", e)
        }
        notifyChanged()
    }

    fun writeSamplePng() {
        writePng(Payloads.makeSamplePngBytes())
    }

    fun writePng(bytes: ByteArray) {
        try {
            host.writeImagePng(surfaceToken, bytes)
            clearError()
            lastPngBytes = bytes.copyOf()
            lastPlainText = null
            lastRich = null
            lastFiles = null
            operationCount += 1
            record("Wrote PNG (${bytes.size} B)")
            probeFormatsInternal()
        } catch (e: WireCodec.DirectException) {
            recordFailure("Write PNG Rejected", e)
        } catch (e: Exception) {
            recordFailure("Write PNG Rejected", e)
        }
        notifyChanged()
    }

    fun readPng() {
        try {
            val bytes = host.readImagePng(surfaceToken)
            lastPngBytes = bytes
            clearError()
            operationCount += 1
            val msg = if (bytes == null) "Read PNG (empty)" else "Read PNG (${bytes.size} B)"
            record(msg)
            probeFormatsInternal()
        } catch (e: WireCodec.DirectException) {
            recordFailure("Read PNG Failed", e)
        } catch (e: Exception) {
            recordFailure("Read PNG Failed", e)
        }
        notifyChanged()
    }

    fun writeFiles(entries: List<String>) {
        try {
            host.writeFiles(surfaceToken, entries)
            clearError()
            lastFiles = entries.toList()
            lastPlainText = null
            lastRich = null
            lastPngBytes = null
            operationCount += 1
            record("Wrote ${entries.size} file URI(s)")
            probeFormatsInternal()
        } catch (e: WireCodec.DirectException) {
            recordFailure("Write Files Rejected", e)
        } catch (e: Exception) {
            recordFailure("Write Files Rejected", e)
        }
        notifyChanged()
    }

    fun readFiles() {
        try {
            val files = host.readFiles(surfaceToken)
            lastFiles = files
            clearError()
            operationCount += 1
            val msg = if (files == null) "Read files (empty)" else "Read ${files.size} file URI(s)"
            record(msg)
            probeFormatsInternal()
        } catch (e: WireCodec.DirectException) {
            recordFailure("Read Files Failed", e)
        } catch (e: Exception) {
            recordFailure("Read Files Failed", e)
        }
        notifyChanged()
    }

    fun clearClipboard() {
        try {
            host.clear(surfaceToken)
            lastPlainText = null
            lastRich = null
            lastPngBytes = null
            lastFiles = null
            clearError()
            operationCount += 1
            record("Cleared clipboard")
            probeFormatsInternal()
        } catch (e: WireCodec.DirectException) {
            recordFailure("Clear Failed", e)
        } catch (e: Exception) {
            recordFailure("Clear Failed", e)
        }
        notifyChanged()
    }

    fun probeFormats() {
        try {
            probeFormatsInternal()
            clearError()
            operationCount += 1
            val present = formatPresence.entries
                .filter { it.value }
                .joinToString(",") { it.key.name }
                .ifEmpty { "none" }
            record("Probed formats: hasText=$hasText formats=[$present]")
        } catch (e: WireCodec.DirectException) {
            recordFailure("Format Probe Failed", e)
        } catch (e: Exception) {
            recordFailure("Format Probe Failed", e)
        }
        notifyChanged()
    }

    fun runValidationProbe(probe: ValidationProbe) {
        when (probe) {
            ValidationProbe.EmbeddedNulText -> writePlainText("hello\u0000world")
            ValidationProbe.BadPngHeader -> writePng("NOT_A_PNG_HEADER".toByteArray(Charsets.UTF_8))
            ValidationProbe.EmptyFileList -> writeFiles(emptyList())
            ValidationProbe.EmptyRichPayload -> writeRichPayload(RichClipboardPayload(null, null, null))
            ValidationProbe.NulFilePath -> writeFiles(listOf("content://example/bad\u0000.txt"))
            ValidationProbe.TooManyFiles -> {
                val overCap = List(NvClipboardPolicy.CLIPBOARD_MAX_FILE_LIST_COUNT + 1) { idx ->
                    "content://example/file-$idx.txt"
                }
                writeFiles(overCap)
            }
        }
    }

    fun clearLog() {
        history.clear()
        clearError()
        notifyChanged()
    }

    internal fun restoreUiState(
        operationCount: Int,
        lastOperation: String,
        lastError: String?,
        lastErrorStatus: Int?,
        savedLogs: List<String>,
    ) {
        this.operationCount = operationCount
        this.lastOperation = lastOperation
        this.lastError = lastError
        this.lastErrorStatus = lastErrorStatus
        history.clear()
        for (line in savedLogs.take(MAX_HISTORY)) {
            history.addLast(line)
        }
        nextLogId = maxOf(1, operationCount + savedLogs.size + 1)
        try {
            probeFormatsInternal()
        } catch (_: Exception) {
            // Leave defaults if clipboard service is unavailable during restore.
        }
    }

    private fun clearError() {
        lastError = null
        lastErrorStatus = null
    }

    private fun probeFormatsInternal() {
        hasText = host.hasText(surfaceToken)
        formatPresence = ClipboardFormat.entries.associateWith { fmt ->
            host.hasFormat(surfaceToken, fmt)
        }
    }

    private fun record(message: String) {
        lastOperation = message
        appendLog("#${nextLogId++} OK: $message")
    }

    private fun recordFailure(operation: String, error: WireCodec.DirectException) {
        val formatted = Payloads.formatDirectError(error)
        lastOperation = operation
        lastError = formatted
        lastErrorStatus = error.statusCode()
        appendLog("#${nextLogId++} ERR: $operation -> $formatted")
    }

    private fun recordFailure(operation: String, error: Exception) {
        val formatted = Payloads.formatDirectError(error)
        lastOperation = operation
        lastError = formatted
        lastErrorStatus = null
        appendLog("#${nextLogId++} ERR: $operation -> $formatted")
    }

    private fun appendLog(line: String) {
        history.addFirst(line)
        while (history.size > MAX_HISTORY) {
            history.removeLast()
        }
    }

    private fun notifyChanged() {
        onChanged?.invoke()
    }

    companion object {
        const val DEFAULT_SURFACE_TOKEN: Long = 1L
        const val MAX_HISTORY: Int = 50
    }
}
