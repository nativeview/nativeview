package io.github.nativeview.linking.showcase

import io.github.nativeview.host.WireCodec
import io.github.nativeview.linking.LinkingNative
import io.github.nativeview.linking.UrlValidator

data class LogEntry(
    val sequence: Int,
    val action: String,
    val detail: String,
    val status: String,
)

enum class UrlPreset(val label: String, val url: String) {
    HTTPS("HTTPS Docs", "https://nativeview.dev/docs"),
    MAILTO("Mailto", "mailto:hello@nativeview.dev"),
    NVDEMO("nvdemo://", "nvdemo://room/42?tab=chat"),
    NV("nv://", "nv://settings/appearance"),
}

enum class ValidationProbe(val label: String) {
    EMPTY("Empty URL"),
    OVERSIZED("> 8 KiB URL"),
    SPACE("Interior Space"),
    NUL_BYTE("Embedded NUL"),
    JAVASCRIPT("javascript:"),
    FILE_SCHEME("file:///etc/passwd"),
    DATA_SCHEME("data:text/html"),
    MISSING_SCHEME("no-scheme.dev/docs");

    fun buildPayload(): String = when (this) {
        EMPTY -> "   "
        OVERSIZED -> "https://example.com/" + "a".repeat(UrlValidator.maxUrlBytes() + 1)
        SPACE -> "https://example.com/has space"
        NUL_BYTE -> "https://example.com/a\u0000b"
        JAVASCRIPT -> "javascript:alert(1)"
        FILE_SCHEME -> "file:///etc/passwd"
        DATA_SCHEME -> "data:text/html,<h1>x</h1>"
        MISSING_SCHEME -> "no-scheme.dev/docs"
    }
}

/**
 * Interactive state holder driving [LinkingNative.Opener] (backed by
 * [io.github.nativeview.linking.NativeLinkingHost.createIntentOpener]) and single-source
 * [UrlValidator] caps generated from `DEEP_LINK_POLICY`.
 */
class ShowcaseController(
    private val opener: LinkingNative.Opener,
) {
    private val _inboundHistory = ArrayDeque<String>()
    private val _events = ArrayDeque<LogEntry>()
    private var nextSeq = 1

    var surfaceId: Int = 0
        private set
    var initialUrl: String? = null
        private set
    var lastCanOpenUrl: String? = null
        private set
    var lastCanOpenResult: Boolean? = null
        private set
    var lastOperation: String = "Ready"
        private set
    var lastError: String? = null
        private set
    var openedCount: Int = 0
        private set

    val inboundHistory: List<String>
        get() = _inboundHistory.toList()

    val events: List<LogEntry>
        get() = _events.toList()

    fun attachSurface(surfaceId: Int, launchUrl: String?) {
        this.surfaceId = surfaceId
        if (launchUrl != null) {
            recordInbound("launchIntent", launchUrl, isInitial = true)
        } else {
            recordLog("attach", "surface=#$surfaceId (no launch URL)", "OK")
        }
    }

    fun onIncomingIntentUrl(raw: String?) {
        if (raw == null) return
        recordInbound("onNewIntent", raw, isInitial = false)
    }

    fun checkCanOpen(raw: String): Boolean {
        lastCanOpenUrl = raw
        return try {
            val validated = UrlValidator.validateOutgoingUrl(raw, false)
            val colon = validated.indexOf(':')
            val allowed = try {
                UrlValidator.validateOutgoingUrl(validated, true)
                opener.canOpen(validated) == 1
            } catch (_: WireCodec.DirectException) {
                false
            }
            if (colon <= 0) {
                lastCanOpenResult = false
                return false
            }
            lastCanOpenResult = allowed
            lastError = null
            lastOperation = if (allowed) "canOpen: Allowed" else "canOpen: Denied"
            recordLog("canOpen", "$validated -> $allowed", if (allowed) "OK" else "DENIED")
            allowed
        } catch (e: WireCodec.DirectException) {
            lastCanOpenResult = false
            lastError = "status=${e.statusCode()} (${e.message})"
            lastOperation = "canOpen Rejected"
            recordLog("canOpen", "$raw -> status=${e.statusCode()}", "INVALID_ARG")
            false
        }
    }

    fun openUrl(raw: String): Int {
        return try {
            val validated = UrlValidator.validateOutgoingUrl(raw, true)
            val status = opener.open(validated)
            if (status == WireCodec.ModStatus.OK.code) {
                openedCount += 1
                lastError = null
                lastOperation = "Opened $validated"
                recordLog("open", validated, "OK")
            } else {
                lastError = "open failed: status=$status"
                lastOperation = "open Failed ($status)"
                recordLog("open", "$validated -> status=$status", "ERR($status)")
            }
            status
        } catch (e: WireCodec.DirectException) {
            lastError = "status=${e.statusCode()} (${e.message})"
            lastOperation = "open Rejected"
            recordLog("open", "$raw -> status=${e.statusCode()}", "REJECTED")
            e.statusCode()
        }
    }

    /**
     * Runs a negative validation probe and verifies it is rejected with exact
     * [WireCodec.ModStatus.INVALID_ARG] without invoking [opener].
     */
    fun runValidationProbe(probe: ValidationProbe): Int {
        val payload = probe.buildPayload()
        return try {
            UrlValidator.validateOutgoingUrl(payload, true)
            lastError = "Unexpectedly accepted probe ${probe.label}"
            lastOperation = "Probe Failed: ${probe.label}"
            recordLog("probe", "${probe.label} -> unexpectedly accepted", "FAIL")
            WireCodec.ModStatus.OK.code
        } catch (e: WireCodec.DirectException) {
            val code = e.statusCode()
            val expected = WireCodec.ModStatus.INVALID_ARG.code
            if (code == expected) {
                lastError = null
                lastOperation = "Probe Rejected (${probe.label}: INVALID_ARG)"
                recordLog("probe", "${probe.label} -> INVALID_ARG ($code)", "PASS")
            } else {
                lastError = "Probe ${probe.label} returned unexpected status=$code"
                lastOperation = "Probe Unexpected Status ($code)"
                recordLog("probe", "${probe.label} -> status=$code (expected $expected)", "FAIL")
            }
            code
        }
    }

    fun clearLog() {
        _events.clear()
        lastError = null
        lastOperation = "Cleared log"
    }

    private fun recordInbound(action: String, raw: String, isInitial: Boolean) {
        val validated = UrlValidator.validateContractUrl(raw)
        if (validated == null) {
            lastError = "Inbound URL rejected by linking contract"
            lastOperation = "$action Rejected"
            recordLog(action, raw, "INVALID_ARG")
            return
        }
        if (isInitial) {
            initialUrl = validated
        }
        val cap = UrlValidator.maxPendingUrls()
        if (_inboundHistory.size >= cap) {
            _inboundHistory.removeLast()
        }
        _inboundHistory.addFirst(validated)
        lastError = null
        lastOperation = "$action: $validated"
        recordLog(action, validated, "OK")
    }

    private fun recordLog(action: String, detail: String, status: String) {
        if (_events.size >= MAX_LOG_ENTRIES) {
            _events.removeLast()
        }
        _events.addFirst(LogEntry(nextSeq++, action, detail, status))
    }

    companion object {
        private const val MAX_LOG_ENTRIES = 40
    }
}
