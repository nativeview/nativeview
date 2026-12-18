package io.github.nativeview.storage.showcase

import android.content.Context
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.StorageClient
import io.github.nativeview.hybrid.StorageDirectConstants
import io.github.nativeview.showcase.BoundedLog
import io.github.nativeview.showcase.ResultLogEntry
import io.github.nativeview.showcase.record
import io.github.nativeview.storage.AndroidStorageHost
import io.github.nativeview.storage.StorageCodec
import io.github.nativeview.storage.StorageWriteOp
import java.nio.charset.StandardCharsets

private class AndroidStorageClientTransport(
    private val hostProvider: () -> AndroidStorageHost,
) : NvTransport {
    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        val r = WireCodec.Reader(request)
        val ns = r.readStr()
        val key = r.readBytes()
        return when (methodId) {
            StorageDirectConstants.METHOD_GET -> {
                r.requireEnd()
                val v = hostProvider().get(ns, key) ?: return byteArrayOf(0)
                ByteArray(1 + v.size).also { it[0] = 1; System.arraycopy(v, 0, it, 1, v.size) }
            }
            StorageDirectConstants.METHOD_PUT -> {
                val v = r.readBytes()
                r.requireEnd()
                hostProvider().put(ns, key, v)
                ByteArray(0)
            }
            StorageDirectConstants.METHOD_DELETE -> {
                r.requireEnd()
                val removed = hostProvider().delete(ns, key)
                WireCodec.Writer().apply { putBool(removed) }.toByteArray()
            }
            else -> throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
        }
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        try {
            onComplete.onComplete(0, invokeSync(serviceId, methodId, request))
        } catch (e: WireCodec.DirectException) {
            onComplete.onComplete(e.statusCode(), ByteArray(0))
        }
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

data class ShowcaseEntryRow(
    val keyText: String,
    val rawKey: ByteArray,
    val rawValue: ByteArray,
    val displayValue: String,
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
    val client: StorageClient = StorageClient(AndroidStorageClientTransport { host })

    private val logEntries = BoundedLog<ResultLogEntry>(MAX_LOG_ENTRIES)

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
    var lastReadKey: String? = null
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

    val logs: List<ResultLogEntry>
        get() = logEntries.snapshot

    val keyCount: Int
        get() = entries.size

    val counterValue: UInt
        get() = counterRaw?.let(ShowcasePresets::decodeCounterBytes) ?: 0u

    init {
        reload("Loaded")
    }

    fun switchNamespace(newNamespace: String): Boolean {
        return try {
            StorageCodec.validateNamespace(newNamespace)
            namespace = newNamespace
            lastReadBytes = null
            lastReadKey = null
            reload("Namespace -> $newNamespace")
            true
        } catch (e: WireCodec.DirectException) {
            recordDirectError("Switch Namespace", e)
            false
        }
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

            // Read preset keys directly via O(1) get() so >256 entries never hide them.
            themePref = host.get(
                namespace,
                ShowcasePresets.KEY_THEME_PREF.toByteArray(StandardCharsets.UTF_8),
            )?.let { String(it, StandardCharsets.UTF_8) }
            draftNote = host.get(
                namespace,
                ShowcasePresets.KEY_DRAFT_NOTE.toByteArray(StandardCharsets.UTF_8),
            )?.let { String(it, StandardCharsets.UTF_8) }
            counterRaw = host.get(
                namespace,
                ShowcasePresets.KEY_COUNTER_BYTES.toByteArray(StandardCharsets.UTF_8),
            )?.copyOf()

            entries = scanned.map { entry ->
                val keyText = String(entry.key, StandardCharsets.UTF_8)
                ShowcaseEntryRow(
                    keyText = keyText,
                    rawKey = entry.key,
                    rawValue = entry.value,
                    displayValue = ShowcasePresets.formatDisplayValue(entry.value, key = keyText),
                )
            }
            clearError()
            lastOp = label
            statusText = "Status: OK (${entries.size} keys in '$namespace')"
            logEntries.record("$label [SharedPreferences] ns=$namespace keys=${entries.size}", isError = false)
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
        val next = counterValue + 1u
        return putRaw(
            ShowcasePresets.KEY_COUNTER_BYTES.toByteArray(StandardCharsets.UTF_8),
            ShowcasePresets.encodeCounterBytes(next),
            "Incremented counter_bytes",
        )
    }

    fun batchSeed(): Boolean {
        val next = counterValue + 1u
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
            StorageCodec.validateValue(value)
            client.put(namespace, key, value)
            lastReadBytes = value.copyOf()
            lastReadKey = String(key, StandardCharsets.UTF_8)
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
            val value = client.get(namespace, key)
            val keyLabel = String(key, StandardCharsets.UTF_8)
            lastReadBytes = value?.copyOf()
            lastReadKey = if (value != null) keyLabel else null
            clearError()
            lastOp = "Get"
            if (value != null) {
                statusText = "Status: read ${value.size} B for '$keyLabel'"
                logEntries.record("GET $namespace/$keyLabel -> ${value.size} B", isError = false)
            } else {
                statusText = "Status: key '$keyLabel' not found"
                logEntries.record("GET $namespace/$keyLabel -> <not found>", isError = false)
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
            val removed = client.delete(namespace, key)
            if (removed) {
                lastReadBytes = null
                lastReadKey = null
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
            lastReadKey = null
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
            logEntries.record("PROBE ${probe.label} FAIL: ${status.name}", isError = true)
        } else {
            clearError()
            lastOp = "Probe OK"
            statusText = "Probe ${probe.label}: rejected with ${status.name} (${caught.statusCode()})"
            logEntries.record("PROBE ${probe.label} -> ${status.name}: ${caught.message}", isError = false)
        }
        return status
    }

    fun clearLogs() {
        logEntries.clear()
        statusText = "Log cleared"
    }

    fun clearAllForTeardown() {
        lastReadBytes = null
        lastReadKey = null
        host.clearAllPreferences()
    }

    fun formattedLastRead(): String {
        val bytes = lastReadBytes ?: return "<not found>"
        return ShowcasePresets.formatDisplayValue(bytes, key = lastReadKey)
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
        logEntries.record("ERR $action -> ${status.name} (${error.statusCode()})", isError = true)
    }

    companion object {
        const val DEFAULT_PREFS_NAME: String = "io.github.nativeview.storage.showcase"
        const val MAX_LOG_ENTRIES: Int = 50
        const val DEFAULT_SCAN_LIMIT: Int = 256
    }
}
