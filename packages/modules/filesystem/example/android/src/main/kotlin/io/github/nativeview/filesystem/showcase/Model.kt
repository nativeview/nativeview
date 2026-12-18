package io.github.nativeview.filesystem.showcase

import io.github.nativeview.filesystem.AndroidFilesystemHost
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.FileFilter
import io.github.nativeview.hybrid.FilePickerOptions
import io.github.nativeview.hybrid.FilesystemClient
import io.github.nativeview.hybrid.SaveFileOptions
import io.github.nativeview.hybrid.StandardPathKind
import io.github.nativeview.showcase.BoundedLog
import io.github.nativeview.showcase.ResultLogEntry
import io.github.nativeview.showcase.record
import java.io.File
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction
import java.nio.charset.StandardCharsets

data class SandboxEntry(
    val relativePath: String,
    val isDirectory: Boolean,
    val sizeBytes: Long,
)

enum class ValidationProbe(val label: String) {
    EMPTY_PATH("Empty Path"),
    WHITESPACE_PATH("Whitespace Path"),
    NUL_PATH("NUL Byte Path"),
    CONTROL_CHAR_PATH("Control Char Path"),
    TRAVERSAL_PATH("Traversal Path"),
    BAD_FILTER_EXT("Bad Filter Ext"),
}

/**
 * Stateful showcase model coordinating [AndroidFilesystemHost] directory queries, SAF picker
 * requests, app-private sandbox file I/O, validation probes, and a bounded operation log.
 */
class ShowcaseModel(
    val host: AndroidFilesystemHost,
) {
    private val client: FilesystemClient = FilesystemClient(host, SURFACE_TOKEN)
    private val resolvedDirectories = LinkedHashMap<StandardPathKind, String>()
    private val logEntries = BoundedLog<ResultLogEntry>(MAX_LOG_ENTRIES)
    private var nextRequestId = 1L

    var statusText: String = "Ready"
        private set
    var lastError: String? = null
        private set
    var lastErrorStatus: Int? = null
        private set
    var lastReadback: String = "(no file read yet)"
        private set
    var lastExistsResult: Boolean? = null
        private set
    var lastPickerSummary: String = "No SAF dialog run yet"
        private set
    var lastPickedPaths: List<String> = emptyList()
        private set
    var lastSavedUri: String? = null
        private set
    var lastProbeStatus: WireCodec.ModStatus? = null
        private set
    var pendingRequestId: Long? = null
        private set
    var sandboxListing: List<SandboxEntry> = emptyList()
        private set

    val directories: Map<StandardPathKind, String>
        get() = LinkedHashMap(resolvedDirectories)

    val logs: List<ResultLogEntry>
        get() = logEntries.snapshot

    fun sandboxRoot(): File {
        val dataPath = client.standardPath(StandardPathKind.Data)
        val root = File(dataPath, "showcase_sandbox")
        if (!root.exists() && !root.mkdirs() && !root.exists()) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.IO_ERROR.code,
                "failed to create sandbox directory: ${root.absolutePath}",
            )
        }
        return root
    }

    fun queryDirectory(kind: StandardPathKind): String? {
        return try {
            val path = client.standardPath(kind)
            resolvedDirectories[kind] = path
            clearError()
            statusText = "${kind.name} -> $path"
            logEntries.record("DIR ${kind.name}: $path", isError = false)
            path
        } catch (e: WireCodec.DirectException) {
            recordDirectError("standardPath(${kind.name})", e)
            null
        }
    }

    fun queryAllDirectories(): Map<StandardPathKind, String> {
        var count = 0
        for (kind in StandardPathKind.entries) {
            try {
                resolvedDirectories[kind] = client.standardPath(kind)
                count += 1
            } catch (e: WireCodec.DirectException) {
                recordDirectError("standardPath(${kind.name})", e)
                return directories
            }
        }
        clearError()
        statusText = "Resolved $count/${StandardPathKind.entries.size} standard directories"
        logEntries.record("DIRS resolved $count standard paths", isError = false)
        return directories
    }

    fun writeTextFile(relativePath: String, content: String): Boolean {
        return try {
            val bytes = content.toByteArray(StandardCharsets.UTF_8)
            writeBytesChecked(relativePath, bytes)
            lastReadback = content
            lastExistsResult = true
            clearError()
            statusText = "Wrote text $relativePath (${bytes.size} B)"
            logEntries.record("WRITE text $relativePath (${bytes.size} B)", isError = false)
            refreshSandboxListing()
            true
        } catch (e: WireCodec.DirectException) {
            recordDirectError("writeText($relativePath)", e)
            false
        }
    }

    fun writeBinarySample(relativePath: String, payload: ByteArray = SAMPLE_BYTES): Boolean {
        return try {
            writeBytesChecked(relativePath, payload)
            lastReadback = formatBytesPreview(payload)
            lastExistsResult = true
            clearError()
            statusText = "Wrote binary $relativePath (${payload.size} B)"
            logEntries.record("WRITE bytes $relativePath (${payload.size} B)", isError = false)
            refreshSandboxListing()
            true
        } catch (e: WireCodec.DirectException) {
            recordDirectError("writeBytes($relativePath)", e)
            false
        }
    }

    fun readFile(relativePath: String): ByteArray? {
        return try {
            val target = resolveSandboxFile(relativePath)
            if (!target.isFile) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.NOT_FOUND.code,
                    "sandbox file not found: $relativePath",
                )
            }
            val bytes = try {
                target.readBytes()
            } catch (e: IOException) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.IO_ERROR.code,
                    "failed to read $relativePath: ${e.message}",
                )
            }
            lastReadback = formatBytesPreview(bytes)
            lastExistsResult = true
            clearError()
            statusText = "Read $relativePath (${bytes.size} B)"
            logEntries.record("READ $relativePath (${bytes.size} B)", isError = false)
            bytes
        } catch (e: WireCodec.DirectException) {
            recordDirectError("read($relativePath)", e)
            null
        }
    }

    fun checkExists(relativePath: String): Boolean {
        return try {
            val target = resolveSandboxFile(relativePath)
            val exists = target.exists()
            lastExistsResult = exists
            clearError()
            statusText = "Exists($relativePath) = $exists"
            logEntries.record("EXISTS $relativePath -> $exists", isError = false)
            exists
        } catch (e: WireCodec.DirectException) {
            recordDirectError("exists($relativePath)", e)
            false
        }
    }

    fun deleteFile(relativePath: String): Boolean {
        return try {
            val target = resolveSandboxFile(relativePath)
            if (!target.exists()) {
                lastExistsResult = false
                clearError()
                statusText = "Nothing to delete: $relativePath"
                logEntries.record("DELETE $relativePath -> deleted=false", isError = false)
                refreshSandboxListing()
                return false
            }
            if (target.isDirectory && !target.list().isNullOrEmpty()) {
                lastExistsResult = true
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.IO_ERROR.code,
                    "directory not empty: $relativePath",
                )
            }
            val deleted = target.delete()
            if (!deleted) {
                lastExistsResult = target.exists()
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.IO_ERROR.code,
                    "failed to delete: $relativePath",
                )
            }
            lastExistsResult = false
            clearError()
            statusText = "Deleted $relativePath"
            logEntries.record("DELETE $relativePath -> deleted=true", isError = false)
            refreshSandboxListing()
            true
        } catch (e: WireCodec.DirectException) {
            recordDirectError("delete($relativePath)", e)
            false
        }
    }

    fun refreshSandboxListing(): List<SandboxEntry> {
        val root = sandboxRoot()
        val collected = ArrayList<SandboxEntry>()
        collectEntries(root, "", collected)
        collected.sortBy { it.relativePath }
        sandboxListing = collected
        return collected
    }

    fun launchPickSingle(
        filters: List<FileFilter> = DEFAULT_TEXT_FILTERS,
        onCompleted: (() -> Unit)? = null,
    ): Long {
        val opts = FilePickerOptions(
            title = "Open Document",
            filters = filters,
            allowMultiple = false,
            pickDirectories = false,
        )
        return launchPick(opts, "Open Single", onCompleted)
    }

    fun launchPickMultiple(
        filters: List<FileFilter> = DEFAULT_MEDIA_FILTERS,
        onCompleted: (() -> Unit)? = null,
    ): Long {
        val opts = FilePickerOptions(
            title = "Open Multiple Documents",
            filters = filters,
            allowMultiple = true,
            pickDirectories = false,
        )
        return launchPick(opts, "Open Multiple", onCompleted)
    }

    fun launchPickDirectory(onCompleted: (() -> Unit)? = null): Long {
        val opts = FilePickerOptions(
            title = "Open Folder",
            allowMultiple = false,
            pickDirectories = true,
        )
        return launchPick(opts, "Open Folder", onCompleted)
    }

    fun launchSaveFile(
        defaultName: String,
        filters: List<FileFilter> = DEFAULT_TEXT_FILTERS,
        onCompleted: (() -> Unit)? = null,
    ): Long {
        val reqId = allocateRequestId()
        pendingRequestId = reqId
        statusText = "Launching Save Document (#$reqId)..."
        val opts = SaveFileOptions(
            title = "Save Document",
            defaultName = defaultName.ifBlank { "showcase-export.txt" },
            filters = filters,
        )
        host.saveFile(SURFACE_TOKEN, reqId, opts) { code, uri ->
            if (pendingRequestId == reqId) pendingRequestId = null
            val status = WireCodec.ModStatus.fromCode(code)
            if (status == WireCodec.ModStatus.OK) {
                lastSavedUri = uri
                clearError()
                lastPickerSummary = if (uri != null) "Saved: $uri" else "Save dismissed (no URI)"
                statusText = lastPickerSummary
                logEntries.record("SAF save #$reqId -> ${uri ?: "dismissed"}", isError = false)
            } else {
                lastErrorStatus = code
                lastError = "${status.name} ($code)"
                lastPickerSummary = "Save failed: ${status.name} ($code)"
                statusText = lastPickerSummary
                logEntries.record("SAF save #$reqId -> ${status.name} ($code)", isError = true)
            }
            onCompleted?.invoke()
        }
        return reqId
    }

    fun cancelPendingPicker(): Boolean {
        val reqId = pendingRequestId ?: return false
        host.cancel(SURFACE_TOKEN, reqId)
        return true
    }

    fun runValidationProbe(probe: ValidationProbe): WireCodec.ModStatus {
        val caught = try {
            when (probe) {
                ValidationProbe.EMPTY_PATH -> validateRelativePath("")
                ValidationProbe.WHITESPACE_PATH -> validateRelativePath("   \t ")
                ValidationProbe.NUL_PATH -> validateRelativePath("bad\u0000name.txt")
                ValidationProbe.CONTROL_CHAR_PATH -> validateRelativePath("bad\u0007name.txt")
                ValidationProbe.TRAVERSAL_PATH -> validateRelativePath("../escape.txt")
                ValidationProbe.BAD_FILTER_EXT -> validateFilterExtensions(
                    FileFilter("Broken", listOf("bad/ext", "a;b", "a?b", "bad\u0000ext")),
                )
            }
            throw IllegalStateException("Validation probe ${probe.label} unexpectedly passed")
        } catch (e: WireCodec.DirectException) {
            e
        }
        val status = WireCodec.ModStatus.fromCode(caught.statusCode())
        lastProbeStatus = status
        if (status != WireCodec.ModStatus.INVALID_ARG) {
            lastErrorStatus = caught.statusCode()
            lastError = "Probe ${probe.label} returned unexpected ${status.name} (${caught.statusCode()})"
            statusText = lastError!!
            logEntries.record("PROBE ${probe.label} FAIL: ${status.name}", isError = true)
        } else {
            clearError()
            statusText = "Probe ${probe.label}: rejected with ${status.name} (${caught.statusCode()})"
            logEntries.record("PROBE ${probe.label} -> ${status.name}: ${caught.message}", isError = false)
        }
        return status
    }

    fun clearLogs() {
        logEntries.clear()
        statusText = "Log cleared"
    }

    private fun launchPick(
        opts: FilePickerOptions,
        label: String,
        onCompleted: (() -> Unit)?,
    ): Long {
        val reqId = allocateRequestId()
        pendingRequestId = reqId
        statusText = "Launching $label (#$reqId)..."
        host.pickFiles(SURFACE_TOKEN, reqId, opts) { code, paths ->
            if (pendingRequestId == reqId) pendingRequestId = null
            val status = WireCodec.ModStatus.fromCode(code)
            if (status == WireCodec.ModStatus.OK) {
                val safePaths = paths.orEmpty()
                lastPickedPaths = safePaths
                clearError()
                lastPickerSummary = if (safePaths.isEmpty()) {
                    "$label dismissed (0 selected)"
                } else {
                    "$label selected ${safePaths.size}: ${safePaths.joinToString(", ")}"
                }
                statusText = lastPickerSummary
                logEntries.record("SAF $label #$reqId -> ${safePaths.size} URI(s)", isError = false)
            } else {
                lastErrorStatus = code
                lastError = "${status.name} ($code)"
                lastPickerSummary = "$label failed: ${status.name} ($code)"
                statusText = lastPickerSummary
                logEntries.record("SAF $label #$reqId -> ${status.name} ($code)", isError = true)
            }
            onCompleted?.invoke()
        }
        return reqId
    }

    private fun writeBytesChecked(relativePath: String, bytes: ByteArray) {
        if (bytes.size > MAX_SANDBOX_WRITE_BYTES) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "payload exceeds sandbox cap ($MAX_SANDBOX_WRITE_BYTES B)",
            )
        }
        val target = resolveSandboxFile(relativePath)
        val parent = target.parentFile
        if (parent != null && !parent.exists() && !parent.mkdirs() && !parent.exists()) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.IO_ERROR.code,
                "failed to create parent directory for $relativePath",
            )
        }
        try {
            target.writeBytes(bytes)
        } catch (e: IOException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.IO_ERROR.code,
                "failed to write $relativePath: ${e.message}",
            )
        }
    }

    private fun resolveSandboxFile(relativePath: String): File {
        validateRelativePath(relativePath)
        val root: File
        val resolved: File
        try {
            root = sandboxRoot().canonicalFile
            resolved = File(root, relativePath).canonicalFile
        } catch (e: IOException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.IO_ERROR.code,
                "failed to canonicalize path $relativePath: ${e.message}",
            )
        }
        val rootPrefix = root.path + File.separator
        if (resolved.path != root.path && !resolved.path.startsWith(rootPrefix)) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "path escapes sandbox root",
            )
        }
        return resolved
    }

    private fun collectEntries(dir: File, prefix: String, out: MutableList<SandboxEntry>) {
        val children = dir.listFiles().orEmpty()
        for (child in children) {
            val rel = if (prefix.isEmpty()) child.name else "$prefix/${child.name}"
            out.add(SandboxEntry(rel, child.isDirectory, if (child.isFile) child.length() else 0L))
            if (child.isDirectory) {
                collectEntries(child, rel, out)
            }
        }
    }

    private fun allocateRequestId(): Long {
        val id = nextRequestId
        nextRequestId += 1L
        return id
    }

    private fun clearError() {
        lastError = null
        lastErrorStatus = null
    }

    private fun recordDirectError(action: String, error: WireCodec.DirectException) {
        val status = WireCodec.ModStatus.fromCode(error.statusCode())
        lastErrorStatus = error.statusCode()
        lastError = "${status.name} (${error.statusCode()}): ${error.message}"
        statusText = "$action failed: ${status.name}"
        logEntries.record("ERR $action -> ${status.name} (${error.statusCode()})", isError = true)
    }

    companion object {
        const val SURFACE_TOKEN: Long = 1L
        const val MAX_LOG_ENTRIES: Int = 40
        const val MAX_SANDBOX_WRITE_BYTES: Int = 64 * 1024

        val SAMPLE_BYTES: ByteArray = byteArrayOf(0x4E, 0x56, 0x00, 0x01, 0x7F, 0xFE.toByte(), 0xFF.toByte())

        val DEFAULT_TEXT_FILTERS: List<FileFilter> = listOf(
            FileFilter(name = "Text Files", extensions = listOf("txt", "md")),
        )

        val DEFAULT_MEDIA_FILTERS: List<FileFilter> = listOf(
            FileFilter(name = "Images & Text", extensions = listOf("*.png", ".jpg", "txt")),
        )

        fun validateRelativePath(raw: String) {
            if (raw.isEmpty()) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "path must not be empty",
                )
            }
            if (raw.trim() != raw || raw.isBlank()) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "path must not be blank or have leading/trailing whitespace",
                )
            }
            for (ch in raw) {
                if (ch == '\u0000') {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.INVALID_ARG.code,
                        "path must not contain embedded NUL bytes",
                    )
                }
                if (ch.code <= 0x1F || ch.code == 0x7F) {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.INVALID_ARG.code,
                        "path must not contain ASCII control characters",
                    )
                }
            }
            if (raw.startsWith("/") || raw.startsWith("\\") || raw.contains("\\")) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "path must be relative and use '/' separators",
                )
            }
            for (segment in raw.split('/')) {
                if (segment.isEmpty() || segment == "." || segment == "..") {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.INVALID_ARG.code,
                        "path must not contain empty, '.', or '..' traversal segments",
                    )
                }
            }
        }

        /**
         * Validates filter extensions through the canonical [AndroidFilesystemHost.sanitizeExtension]
         * helper and asserts sanitized MIME resolution via [AndroidFilesystemHost.mimeTypesFor].
         */
        fun validateFilterExtensions(filter: FileFilter): Array<String> {
            if (filter.name.isBlank() || filter.extensions.isEmpty()) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "file filter requires a non-blank name and at least one extension",
                )
            }
            for (raw in filter.extensions) {
                val trimmed = raw.trim()
                if (trimmed == "*" || trimmed == "*.*") continue
                if (AndroidFilesystemHost.sanitizeExtension(raw) == null) {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.INVALID_ARG.code,
                        "invalid filter extension rejected by AndroidFilesystemHost.sanitizeExtension: $raw",
                    )
                }
            }
            return AndroidFilesystemHost.mimeTypesFor(listOf(filter))
        }

        fun formatBytesPreview(bytes: ByteArray): String {
            val hasControl = bytes.any { raw ->
                val b = raw.toInt() and 0xFF
                b < 0x09 || b == 0x0B || b == 0x0C || (b in 0x0E..0x1F) || b == 0x7F
            }
            if (!hasControl) {
                try {
                    val decoder = StandardCharsets.UTF_8.newDecoder()
                        .onMalformedInput(CodingErrorAction.REPORT)
                        .onUnmappableCharacter(CodingErrorAction.REPORT)
                    return decoder.decode(ByteBuffer.wrap(bytes)).toString()
                } catch (_: CharacterCodingException) {
                    // Fall through to hex preview for invalid UTF-8 sequences.
                }
            }
            val hex = bytes.joinToString(" ") { b -> String.format("%02X", b.toInt() and 0xFF) }
            return "hex(${bytes.size} B): $hex"
        }
    }
}
