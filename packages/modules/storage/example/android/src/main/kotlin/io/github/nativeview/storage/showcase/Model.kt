package io.github.nativeview.storage.showcase

import android.content.Context
import io.github.nativeview.host.WireCodec
import io.github.nativeview.storage.AndroidStorageHost
import io.github.nativeview.storage.StorageCodec
import io.github.nativeview.storage.StorageWriteOp
import java.nio.charset.StandardCharsets

data class ShowcaseEntryRow(
    val keyText: String,
    val rawKey: ByteArray,
    val rawValue: ByteArray,
    val displayValue: String,
)

data class LogEntry(
    val id: Int,
    val message: String,
    val isError: Boolean,
)

/**
 * Stateful model driving the real [AndroidStorageHost] (`SharedPreferences`) with preset keys,
 * custom CRUD, prefix enumeration, atomic batches, namespace isolation, cross-reload persistence,
 * strict `ModStatus.INVALID_ARG` validation probes, and a bounded operation log.
 */
class ShowcaseModel(
    context: Context,
    val prefsName: String = DEFAULT_PREFS_NAME,
) {
    private val appContext: Context = context.applicationContext ?: context
    var host: AndroidStorageHost = AndroidStorageHost(appContext, prefsName = prefsName)
        private set

    private val logEntries = ArrayList<LogEntry>()
    private var nextLogId = 1

    var namespace: String = ShowcasePresets.DEFAULT_NAMESPACE
        private set
    var prefixFilter: String = ""
        private set
    var entries: List<ShowcaseEntryRow> = emptyList()
        private set
    var themePref: String? = null
        private set
    var draftNote: String? = null
        private set
    var counterRaw: ByteArray? = null
        private set
    var lastReadBytes: ByteArray? = null
        private set
    var lastOp: String = "Loaded"
        private set
    var statusText: String = "Status: OK"
        private set
    var lastError: String? = null
        private set
    var lastErrorStatus: Int? = null
        private set
    var lastProbeStatus: WireCodec.ModStatus? = null
        private set

    val logs: List<LogEntry>
        get() = logEntries.toList()

    val keyCount: Int
        get() = entries.size

    val counterValue: Int
        get() = counterRaw?.let(ShowcasePresets::decodeCounterBytes) ?: 0

    init {
        reload("Loaded")
    }

    fun switchNamespace(newNamespace: String) {
        namespace = newNamespace
        lastReadBytes = null
        reload("Namespace -> $newNamespace")
    }

    fun applyPrefixFilter(filter: String) {
        prefixFilter = filter
        reload(if (filter.isEmpty()) "Cleared Filter" else "Filtered '$filter'")
    }

    fun reopenHost() {
        host = AndroidStorageHost(appContext, prefsName = prefsName)
        reload("Reopened Host")
    }

    fun reload(label: String = "Reloaded") {
        try {
            val prefixBytes = prefixFilter.toByteArray(StandardCharsets.UTF_8)
            val scanned = host.scanPrefix(namespace, prefixBytes, DEFAULT_SCAN_LIMIT)
            val allEntries = if (prefixBytes.isEmpty()) {
                scanned
            } else {
                host.scanPrefix(namespace, ByteArray(0), DEFAULT_SCAN_LIMIT)
            }

            themePref = null
            draftNote = null
            counterRaw = null
            val themeKeyBytes = ShowcasePresets.KEY_THEME_PREF.toByteArray(StandardCharsets.UTF_8)
            val draftKeyBytes = ShowcasePresets.KEY_DRAFT_NOTE.toByteArray(StandardCharsets.UTF_8)
            val counterKeyBytes = ShowcasePresets.KEY_COUNTER_BYTES.toByteArray(StandardCharsets.UTF_8)
            for (entry in allEntries) {
                when {
                    entry.key.contentEquals(themeKeyBytes) ->
                        themePref = String(entry.value, StandardCharsets.UTF_8)
                    entry.key.contentEquals(draftKeyBytes) ->
                        draftNote = String(entry.value, StandardCharsets.UTF_8)
                    entry.key.contentEquals(counterKeyBytes) ->
                        counterRaw = entry.value.copyOf()
                }
            }

            entries = scanned.map { entry ->
                ShowcaseEntryRow(
                    keyText = String(entry.key, StandardCharsets.UTF_8),
                    rawKey = entry.key,
                    rawValue = entry.value,
                    displayValue = ShowcasePresets.formatDisplayValue(entry.value),
                )
            }
            clearError()
            lastOp = label
            statusText = "Status: OK (${entries.size} keys in '$namespace')"
            appendLog("$label [SharedPreferences] ns=$namespace keys=${entries.size}", isError = false)
        } catch (e: WireCodec.DirectException) {
            recordDirectError(label, e)
        }
    }

    fun saveThemePref(): Boolean {
        val next = ShowcasePresets.nextCycleValue(themePref, ShowcasePresets.THEME_PREF_CYCLE)
        return putRaw(
            ShowcasePresets.KEY_THEME_PREF.toByteArray(StandardCharsets.UTF_8),
            next.toByteArray(StandardCharsets.UTF_8),
            "Saved theme_pref",
        )
    }

    fun saveDraftNote(): Boolean {
        val next = ShowcasePresets.nextCycleValue(draftNote, ShowcasePresets.DRAFT_NOTE_CYCLE)
        return putRaw(
            ShowcasePresets.KEY_DRAFT_NOTE.toByteArray(StandardCharsets.UTF_8),
            next.toByteArray(StandardCharsets.UTF_8),
            "Saved draft_note",
        )
    }

    fun incrementCounter(): Boolean {
        val next = counterValue + 1
        return putRaw(
            ShowcasePresets.KEY_COUNTER_BYTES.toByteArray(StandardCharsets.UTF_8),
            ShowcasePresets.encodeCounterBytes(next),
            "Incremented counter_bytes",
        )
    }

    fun batchSeed(): Boolean {
        val next = counterValue + 1
        val ops = listOf(
            StorageWriteOp.Put(
                ShowcasePresets.KEY_THEME_PREF.toByteArray(StandardCharsets.UTF_8),
                ShowcasePresets.THEME_PREF_CYCLE[0].toByteArray(StandardCharsets.UTF_8),
            ),
            StorageWriteOp.Put(
                ShowcasePresets.KEY_DRAFT_NOTE.toByteArray(StandardCharsets.UTF_8),
                ShowcasePresets.DRAFT_NOTE_CYCLE[0].toByteArray(StandardCharsets.UTF_8),
            ),
            StorageWriteOp.Put(
                ShowcasePresets.KEY_COUNTER_BYTES.toByteArray(StandardCharsets.UTF_8),
                ShowcasePresets.encodeCounterBytes(next),
            ),
        )
        return try {
            host.commitBatch(namespace, ops)
            reload("Batch Seeded")
            true
        } catch (e: WireCodec.DirectException) {
            recordDirectError("Batch Seed", e)
            false
        }
    }

    fun putUtf8(key: String, value: String): Boolean =
        putRaw(
            key.toByteArray(StandardCharsets.UTF_8),
            value.toByteArray(StandardCharsets.UTF_8),
            "Put '$key'",
        )

    fun putBinarySample(key: String): Boolean =
        putRaw(
            key.toByteArray(StandardCharsets.UTF_8),
            ShowcasePresets.BINARY_SAMPLE.copyOf(),
            "Put Binary '$key'",
        )

    fun putRaw(key: ByteArray, value: ByteArray, label: String): Boolean {
        return try {
            host.put(namespace, key, value)
            lastReadBytes = value.copyOf()
            reload(label)
            true
        } catch (e: WireCodec.DirectException) {
            recordDirectError(label, e)
            false
        }
    }

    fun getValue(key: String): ByteArray? = getRaw(key.toByteArray(StandardCharsets.UTF_8))

    fun getRaw(key: ByteArray): ByteArray? {
        return try {
            val value = host.get(namespace, key)
            lastReadBytes = value?.copyOf()
            clearError()
            lastOp = "Get"
            val keyLabel = String(key, StandardCharsets.UTF_8)
            if (value != null) {
                statusText = "Status: read ${value.size} B for '$keyLabel'"
                appendLog("GET $namespace/$keyLabel -> ${value.size} B", isError = false)
            } else {
                statusText = "Status: key '$keyLabel' not found"
                appendLog("GET $namespace/$keyLabel -> <not found>", isError = false)
            }
            value
        } catch (e: WireCodec.DirectException) {
            recordDirectError("Get", e)
            null
        }
    }

    fun deleteKey(key: String): Boolean? = deleteRaw(key.toByteArray(StandardCharsets.UTF_8))

    fun deleteRaw(key: ByteArray): Boolean? {
        return try {
            val removed = host.delete(namespace, key)
            if (removed) {
                lastReadBytes = null
            }
            val keyLabel = String(key, StandardCharsets.UTF_8)
            reload(if (removed) "Deleted '$keyLabel'" else "Delete Absent '$keyLabel'")
            removed
        } catch (e: WireCodec.DirectException) {
            recordDirectError("Delete", e)
            null
        }
    }

    fun clearNamespace(): Int {
        return try {
            val removed = host.clear(namespace)
            lastReadBytes = null
            reload("Cleared $removed keys")
            removed
        } catch (e: WireCodec.DirectException) {
            recordDirectError("Clear", e)
            0
        }
    }

    fun runValidationProbe(probe: ValidationProbe): WireCodec.ModStatus {
        val caught = try {
            when (probe) {
                ValidationProbe.EMPTY_NAMESPACE ->
                    host.put("", byteArrayOf(0x6B), byteArrayOf(0x76))
                ValidationProbe.TRAVERSAL_NAMESPACE ->
                    host.put("bad..ns", byteArrayOf(0x6B), byteArrayOf(0x76))
                ValidationProbe.RESERVED_NAMESPACE ->
                    host.put("CON", byteArrayOf(0x6B), byteArrayOf(0x76))
                ValidationProbe.EMPTY_KEY ->
                    host.put(ShowcasePresets.DEFAULT_NAMESPACE, ByteArray(0), byteArrayOf(0x76))
                ValidationProbe.OVERSIZED_KEY ->
                    host.put(
                        ShowcasePresets.DEFAULT_NAMESPACE,
                        ByteArray(StorageCodec.MAX_KEY_LEN + 1) { 0x41 },
                        byteArrayOf(0x76),
                    )
            }
            throw IllegalStateException("Validation probe ${probe.label} unexpectedly succeeded")
        } catch (e: WireCodec.DirectException) {
            e
        }

        val status = WireCodec.ModStatus.fromCode(caught.statusCode())
        lastProbeStatus = status
        if (status != WireCodec.ModStatus.INVALID_ARG) {
            lastErrorStatus = caught.statusCode()
            lastError = "Probe ${probe.label} returned unexpected ${status.name} (${caught.statusCode()})"
            statusText = lastError!!
            appendLog("PROBE ${probe.label} FAIL: ${status.name}", isError = true)
        } else {
            clearError()
            lastOp = "Probe OK"
            statusText = "Probe ${probe.label}: rejected with ${status.name} (${caught.statusCode()})"
            appendLog("PROBE ${probe.label} -> ${status.name}: ${caught.message}", isError = false)
        }
        return status
    }

    fun clearLogs() {
        logEntries.clear()
        statusText = "Log cleared"
    }

    fun clearAllForTeardown() {
        lastReadBytes = null
        host.clearAllPreferences()
    }

    fun formattedLastRead(): String {
        val bytes = lastReadBytes ?: return "<not found>"
        return ShowcasePresets.formatDisplayValue(bytes)
    }

    private fun clearError() {
        lastError = null
        lastErrorStatus = null
    }

    private fun recordDirectError(action: String, error: WireCodec.DirectException) {
        val status = WireCodec.ModStatus.fromCode(error.statusCode())
        lastOp = action
        lastErrorStatus = error.statusCode()
        lastError = "${status.name} (${error.statusCode()}): ${error.message}"
        statusText = "$action failed: ${status.name}"
        appendLog("ERR $action -> ${status.name} (${error.statusCode()})", isError = true)
    }

    private fun appendLog(message: String, isError: Boolean) {
        logEntries.add(0, LogEntry(nextLogId++, message, isError))
        while (logEntries.size > MAX_LOG_ENTRIES) {
            logEntries.removeAt(logEntries.lastIndex)
        }
    }

    companion object {
        const val DEFAULT_PREFS_NAME: String = "io.github.nativeview.storage.showcase"
        const val MAX_LOG_ENTRIES: Int = 50
        const val DEFAULT_SCAN_LIMIT: Int = 256
    }
}
