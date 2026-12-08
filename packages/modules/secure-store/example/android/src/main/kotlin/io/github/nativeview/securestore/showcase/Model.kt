package io.github.nativeview.securestore.showcase

import android.content.Context
import io.github.nativeview.host.WireCodec
import io.github.nativeview.securestore.AndroidKeyStoreProvider
import io.github.nativeview.securestore.AndroidSecureStoreHost
import io.github.nativeview.securestore.SecureStoreKeyProvider
import java.io.File
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction
import java.nio.charset.StandardCharsets
import java.security.GeneralSecurityException
import java.security.KeyStore
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey

enum class DriverMode(val label: String) {
    ANDROID_KEYSTORE("AndroidKeyStore (Hardware)"),
    EPHEMERAL_AES_GCM("Ephemeral AES-256-GCM"),
}

data class LogEntry(
    val id: Int,
    val message: String,
    val isError: Boolean,
)

/**
 * In-memory AES-256 [SecureStoreKeyProvider] injected into [AndroidSecureStoreHost] so the
 * showcase exercises the real AES-256-GCM + AAD + atomic file persistence stack even on JVMs
 * (such as Robolectric) where `AndroidKeyStore` is absent.
 */
class EphemeralAesKeyProvider : SecureStoreKeyProvider {
    private val key: SecretKey = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()

    override fun getOrCreateAesKey(): SecretKey = key
}

/**
 * Stateful model driving two [AndroidSecureStoreHost] instances (production `AndroidKeyStore` and
 * injectable `EphemeralAesKeyProvider`) with presets, UTF-8 + hex readback, entry counts,
 * strict `ModStatus.INVALID_ARG` validation probes, and a bounded operation log.
 */
class ShowcaseModel(
    context: Context,
    initialMode: DriverMode = defaultDriverMode(),
    keystoreStoreDir: File = File((context.applicationContext ?: context).noBackupFilesDir, "nativeview_secure_store"),
    ephemeralStoreDir: File = File((context.applicationContext ?: context).cacheDir, "showcase_secure_store_ephemeral"),
) {
    private val keystoreDir: File = keystoreStoreDir
    private val ephemeralDir: File = ephemeralStoreDir

    init {
        // Fresh EphemeralAesKeyProvider generates a new random AES-256 key; wipe any stale
        // ciphertexts left from an earlier Activity/process instance so GCM auth never fails.
        clearDirectoryFiles(ephemeralDir)
    }

    val keystoreHost: AndroidSecureStoreHost = AndroidSecureStoreHost(
        context = context,
        keyProvider = AndroidKeyStoreProvider(),
        storeDir = keystoreDir,
    )

    val ephemeralHost: AndroidSecureStoreHost = AndroidSecureStoreHost(
        context = context,
        keyProvider = EphemeralAesKeyProvider(),
        storeDir = ephemeralDir,
    )

    private val logEntries = ArrayList<LogEntry>()
    private var nextLogId = 1

    var driverMode: DriverMode = initialMode
        private set
    var pendingBinaryPayload: ByteArray? = null
        private set
    var lastReadBytes: ByteArray? = null
        private set
    var lastExistsResult: Boolean? = null
        private set
    var lastProbeStatus: WireCodec.ModStatus? = null
        private set
    var statusText: String = "Ready (${initialMode.label})"
        private set
    var lastError: String? = null
        private set
    var lastErrorStatus: Int? = null
        private set
    var isSecretRevealed: Boolean = false
        private set

    val activeHost: AndroidSecureStoreHost
        get() = when (driverMode) {
            DriverMode.ANDROID_KEYSTORE -> keystoreHost
            DriverMode.EPHEMERAL_AES_GCM -> ephemeralHost
        }

    val activeStoreDir: File
        get() = when (driverMode) {
            DriverMode.ANDROID_KEYSTORE -> keystoreDir
            DriverMode.EPHEMERAL_AES_GCM -> ephemeralDir
        }

    val logs: List<LogEntry>
        get() = logEntries.toList()

    fun entryCount(): Int {
        if (!activeStoreDir.isDirectory) return 0
        return activeStoreDir.listFiles { file -> file.isFile && file.name.endsWith(".bin") }?.size ?: 0
    }

    fun switchDriver(mode: DriverMode) {
        if (driverMode == mode) return
        driverMode = mode
        clearSensitiveBuffers()
        lastExistsResult = null
        clearError()
        statusText = "Switched driver to ${mode.label}"
        appendLog("DRIVER -> ${mode.label}", isError = false)
    }

    fun selectPreset(preset: SecretPreset) {
        clearPendingBinaryPayload()
        pendingBinaryPayload = if (preset.isBinary) preset.payloadBytes() else null
        clearError()
        statusText = "Loaded preset '${preset.label}'"
        appendLog("PRESET ${preset.label} (${preset.account})", isError = false)
    }

    fun clearBinaryOverride() {
        clearPendingBinaryPayload()
    }

    fun toggleSecretVisibility(): Boolean {
        isSecretRevealed = !isSecretRevealed
        return isSecretRevealed
    }

    fun clearSensitiveBuffers() {
        clearLastReadBytes()
        clearPendingBinaryPayload()
    }

    fun clearEphemeralStore() {
        clearSensitiveBuffers()
        clearDirectoryFiles(ephemeralDir)
    }

    fun setSecret(service: String, account: String, textSecret: String): Boolean {
        val bytes = pendingBinaryPayload?.copyOf() ?: textSecret.toByteArray(StandardCharsets.UTF_8)
        return try {
            setSecretBytes(service, account, bytes)
        } finally {
            bytes.fill(0)
        }
    }

    fun setSecretBytes(service: String, account: String, secret: ByteArray): Boolean {
        return try {
            validateShowcaseLimits(service, account, secret)
            activeHost.set(SURFACE_TOKEN, service, account, secret)
            lastExistsResult = true
            clearError()
            statusText = "Stored ${secret.size} B for ($service, $account)"
            appendLog("SET [${driverMode.label}] $service/$account (${secret.size} B)", isError = false)
            true
        } catch (e: WireCodec.DirectException) {
            recordDirectError("set", e)
            false
        }
    }

    fun getSecret(service: String, account: String): ByteArray? {
        return try {
            validateControlChars(service, account)
            val result = activeHost.get(SURFACE_TOKEN, service, account)
            clearLastReadBytes()
            lastReadBytes = result
            lastExistsResult = result != null
            clearError()
            if (result != null) {
                statusText = "Read ${result.size} B for ($service, $account)"
                appendLog("GET [${driverMode.label}] $service/$account -> ${result.size} B", isError = false)
            } else {
                statusText = "No secret stored for ($service, $account)"
                appendLog("GET [${driverMode.label}] $service/$account -> <not found>", isError = false)
            }
            result
        } catch (e: WireCodec.DirectException) {
            recordDirectError("get", e)
            null
        }
    }

    fun checkExists(service: String, account: String): Boolean? {
        return try {
            validateControlChars(service, account)
            val bytes = activeHost.get(SURFACE_TOKEN, service, account)
            val exists = try {
                bytes != null
            } finally {
                bytes?.fill(0)
            }
            lastExistsResult = exists
            clearError()
            statusText = "Exists($service, $account) = $exists"
            appendLog("EXISTS [${driverMode.label}] $service/$account -> $exists", isError = false)
            exists
        } catch (e: WireCodec.DirectException) {
            recordDirectError("exists", e)
            null
        }
    }

    fun deleteSecret(service: String, account: String): Boolean? {
        return try {
            validateControlChars(service, account)
            val deleted = activeHost.delete(SURFACE_TOKEN, service, account)
            if (deleted) {
                clearSensitiveBuffers()
            }
            lastExistsResult = false
            clearError()
            statusText = if (deleted) {
                "Deleted ($service, $account)"
            } else {
                "No entry existed for ($service, $account)"
            }
            appendLog("DELETE [${driverMode.label}] $service/$account -> deleted=$deleted", isError = false)
            deleted
        } catch (e: WireCodec.DirectException) {
            recordDirectError("delete", e)
            null
        }
    }

    /**
     * Executes a strict validation probe and asserts [WireCodec.DirectException] with exact
     * [WireCodec.ModStatus.INVALID_ARG].
     *
     * - Host key probes (`EMPTY_SERVICE`, `EMPTY_ACCOUNT`, `NUL_SERVICE`, `NUL_ACCOUNT`) invoke
     *   [activeHost] directly so `AndroidSecureStoreHost.validateKey` itself is verified.
     * - Showcase UI input-bound probes (`CONTROL_CHAR_KEY`, `OVERSIZED_SECRET`) verify the
     *   showcase's stricter UI input guards (`validateControlChars`, `validateShowcaseLimits`).
     */
    fun runValidationProbe(probe: ValidationProbe): WireCodec.ModStatus {
        val caught = try {
            when (probe) {
                ValidationProbe.EMPTY_SERVICE ->
                    activeHost.set(SURFACE_TOKEN, "", "probe-acct", byteArrayOf(1))
                ValidationProbe.EMPTY_ACCOUNT ->
                    activeHost.set(SURFACE_TOKEN, PROBE_SERVICE, "", byteArrayOf(1))
                ValidationProbe.NUL_SERVICE ->
                    activeHost.get(SURFACE_TOKEN, "bad\u0000svc", "probe-acct")
                ValidationProbe.NUL_ACCOUNT ->
                    activeHost.get(SURFACE_TOKEN, PROBE_SERVICE, "bad\u0000acct")
                ValidationProbe.CONTROL_CHAR_KEY -> {
                    validateControlChars("bad\u0007svc", "probe-acct")
                    activeHost.get(SURFACE_TOKEN, "bad\u0007svc", "probe-acct")
                }
                ValidationProbe.OVERSIZED_SECRET -> {
                    val oversized = ByteArray(MAX_SECRET_BYTES + 1) { 0x41 }
                    validateShowcaseLimits(PROBE_SERVICE, "oversized", oversized)
                    activeHost.set(SURFACE_TOKEN, PROBE_SERVICE, "oversized", oversized)
                }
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
            statusText = "Probe ${probe.label}: rejected with ${status.name} (${caught.statusCode()})"
            appendLog("PROBE ${probe.label} -> ${status.name}: ${caught.message}", isError = false)
        }
        return status
    }

    fun clearLogs() {
        logEntries.clear()
        statusText = "Log cleared"
    }

    fun formattedUtf8Readback(): String {
        val bytes = lastReadBytes ?: return "<not found>"
        if (!isSecretRevealed) return "<masked, ${bytes.size} B>"
        return formatUtf8(bytes)
    }

    fun formattedHexReadback(): String {
        val bytes = lastReadBytes ?: return "<not found>"
        if (!isSecretRevealed) return "<masked>"
        return formatHex(bytes)
    }

    private fun clearLastReadBytes() {
        lastReadBytes?.fill(0)
        lastReadBytes = null
    }

    private fun clearPendingBinaryPayload() {
        pendingBinaryPayload?.fill(0)
        pendingBinaryPayload = null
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
        appendLog("ERR [${driverMode.label}] $action -> ${status.name} (${error.statusCode()})", isError = true)
    }

    private fun appendLog(message: String, isError: Boolean) {
        logEntries.add(0, LogEntry(nextLogId++, message, isError))
        while (logEntries.size > MAX_LOG_ENTRIES) {
            logEntries.removeAt(logEntries.lastIndex)
        }
    }

    companion object {
        const val SURFACE_TOKEN: Long = 1L
        const val MAX_LOG_ENTRIES: Int = 40
        const val MAX_SECRET_BYTES: Int = 64 * 1024
        const val PROBE_SERVICE: String = "io.github.nativeview.secure-store.probe"

        fun isAndroidKeyStoreAvailable(): Boolean = try {
            KeyStore.getInstance(AndroidKeyStoreProvider.ANDROID_KEYSTORE).load(null)
            true
        } catch (_: GeneralSecurityException) {
            false
        } catch (_: IOException) {
            false
        } catch (_: Exception) {
            false
        }

        private fun clearDirectoryFiles(dir: File) {
            if (!dir.isDirectory) return
            dir.listFiles()?.forEach { file ->
                if (file.isFile) {
                    file.delete()
                }
            }
        }

        fun defaultDriverMode(): DriverMode =
            if (isAndroidKeyStoreAvailable()) DriverMode.ANDROID_KEYSTORE else DriverMode.EPHEMERAL_AES_GCM

        fun validateControlChars(service: String, account: String) {
            for (ch in service) {
                if (ch != '\u0000' && (ch.code <= 0x1F || ch.code == 0x7F)) {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.INVALID_ARG.code,
                        "secure-store service must not contain ASCII control characters",
                    )
                }
            }
            for (ch in account) {
                if (ch != '\u0000' && (ch.code <= 0x1F || ch.code == 0x7F)) {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.INVALID_ARG.code,
                        "secure-store account must not contain ASCII control characters",
                    )
                }
            }
        }

        fun validateShowcaseLimits(service: String, account: String, secret: ByteArray) {
            validateControlChars(service, account)
            if (secret.size > MAX_SECRET_BYTES) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "secret exceeds showcase size cap of $MAX_SECRET_BYTES bytes (got ${secret.size})",
                )
            }
        }

        fun formatUtf8(bytes: ByteArray): String {
            if (bytes.any { it == 0.toByte() || (it.toInt() and 0xFF) < 0x20 || (it.toInt() and 0xFF) == 0x7F }) {
                return "<binary payload, ${bytes.size} B>"
            }
            return try {
                val decoder = StandardCharsets.UTF_8.newDecoder()
                    .onMalformedInput(CodingErrorAction.REPORT)
                    .onUnmappableCharacter(CodingErrorAction.REPORT)
                decoder.decode(ByteBuffer.wrap(bytes)).toString()
            } catch (_: CharacterCodingException) {
                "<non-UTF-8 binary, ${bytes.size} B>"
            }
        }

        fun formatHex(bytes: ByteArray): String {
            if (bytes.isEmpty()) return "(empty)"
            return bytes.joinToString(" ") { b -> String.format("%02X", b.toInt() and 0xFF) }
        }
    }
}
