package io.github.nativeview.notifications.showcase

import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NotificationEventRecord
import io.github.nativeview.hybrid.NotificationPermission
import io.github.nativeview.hybrid.NotificationRequest
import io.github.nativeview.hybrid.NotificationUrgency
import io.github.nativeview.notifications.AndroidNotificationsHost
import io.github.nativeview.notifications.NativeNotificationsHost
import io.github.nativeview.notifications.generated.NvNotificationsPolicy

data class LogEntry(
    val sequence: Int,
    val action: String,
    val detail: String,
    val status: String,
)

enum class ValidationProbe(val label: String) {
    EMPTY_ID("Empty ID"),
    OVERSIZED_ID("ID > cap"),
    OVERSIZED_TITLE("Title > cap"),
    OVERSIZED_BODY("Body > cap"),
    TOO_MANY_ACTIONS("Actions > cap"),
    NUL_IN_ID("NUL in ID");

    fun buildRequest(): NotificationRequest = when (this) {
        EMPTY_ID -> NotificationRequest(id = "   ", title = "Title", body = "Body")
        OVERSIZED_ID -> NotificationRequest(
            id = "x".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_ID_BYTES + 1),
            title = "Title",
            body = "Body",
        )
        OVERSIZED_TITLE -> NotificationRequest(
            id = "probe-title",
            title = "t".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_TITLE_BYTES + 1),
            body = "Body",
        )
        OVERSIZED_BODY -> NotificationRequest(
            id = "probe-body",
            title = "Title",
            body = "b".repeat(NvNotificationsPolicy.MAX_NOTIFICATION_BODY_BYTES + 1),
        )
        TOO_MANY_ACTIONS -> NotificationRequest(
            id = "probe-actions",
            title = "Title",
            body = "Body",
            actionLabels = (1..(NvNotificationsPolicy.MAX_NOTIFICATION_ACTION_LABELS + 1)).map { "Act $it" },
        )
        NUL_IN_ID -> NotificationRequest(id = "bad\u0000id", title = "Title", body = "Body")
    }
}

/**
 * Interactive state holder driving [AndroidNotificationsHost] and single-source
 * [NvNotificationsPolicy] caps.
 */
class ShowcaseController(
    val host: AndroidNotificationsHost,
) {
    private val _events = ArrayDeque<LogEntry>()
    private val _polledRecords = ArrayDeque<NotificationEventRecord>()
    private var nextSeq = 1
    private var nextRequestId = 1L

    var onChanged: (() -> Unit)? = null

    var permission: NotificationPermission = NotificationPermission.NotDetermined
        private set
    var urgency: NotificationUrgency = NotificationUrgency.Normal
    var silent: Boolean = false
    var lastPostedId: String = "nv-demo-1"
    var postedCount: Int = 0
        private set
    var pushWakeCount: Int = 0
        private set
    var lastOperation: String = "Ready"
        private set
    var lastError: String? = null
        private set
    var lastErrorStatus: Int? = null
        private set

    val events: List<LogEntry>
        get() = _events.toList()

    val polledRecords: List<NotificationEventRecord>
        get() = _polledRecords.toList()

    init {
        host.setListener(
            NativeNotificationsHost.EventListener { rec ->
                pushWakeCount += 1
                record("push", "kind=${rec.kind} id=${rec.id} action=${rec.actionIndex}", "EVENT")
                onChanged?.invoke()
            },
        )
        refreshPermission()
    }

    fun refreshPermission(): NotificationPermission {
        return try {
            val perm = host.checkPermission(SURFACE_TOKEN)
            permission = perm
            lastError = null
            lastErrorStatus = null
            lastOperation = "checkPermission: ${perm.name}"
            record("checkPermission", perm.name, "OK")
            onChanged?.invoke()
            perm
        } catch (e: WireCodec.DirectException) {
            recordFailure("checkPermission", e.statusCode(), e.message ?: "DirectException")
            permission
        } catch (e: Exception) {
            recordFailure("checkPermission", WireCodec.ModStatus.INTERNAL_ERROR.code, e.message ?: "Error")
            permission
        }
    }

    fun requestPermission() {
        val reqId = nextRequestId++
        host.requestPermission(SURFACE_TOKEN, reqId) { status, perm ->
            if (status == WireCodec.ModStatus.OK.code && perm != null) {
                permission = perm
                lastError = null
                lastErrorStatus = null
                lastOperation = "requestPermission: ${perm.name}"
                record("requestPermission", perm.name, "OK")
            } else {
                lastErrorStatus = status
                lastError = "requestPermission failed: status=$status"
                lastOperation = "requestPermission Failed ($status)"
                record("requestPermission", "status=$status", "ERR($status)")
            }
            onChanged?.invoke()
        }
    }

    fun postNotification(
        id: String,
        title: String,
        body: String,
        subtitle: String? = "NativeView Android",
        tag: String? = "showcase",
        actions: List<String> = listOf("Reply", "Snooze"),
    ): Boolean {
        val request = NotificationRequest(
            id = id,
            title = title,
            body = body,
            subtitle = subtitle,
            tag = tag,
            urgency = urgency,
            silent = silent,
            actionLabels = actions,
        )
        return try {
            host.scheduleOrShow(SURFACE_TOKEN, request)
            lastPostedId = id
            postedCount += 1
            lastError = null
            lastErrorStatus = null
            lastOperation = "Posted '$id' (${urgency.name}, silent=$silent)"
            record("scheduleOrShow", "id=$id actions=${actions.size}", "OK")
            onChanged?.invoke()
            true
        } catch (e: WireCodec.DirectException) {
            recordFailure("scheduleOrShow", e.statusCode(), e.message ?: "DirectException")
            false
        } catch (e: Exception) {
            recordFailure("scheduleOrShow", WireCodec.ModStatus.INTERNAL_ERROR.code, e.message ?: "Error")
            false
        }
    }

    fun cancelById(id: String): Boolean {
        return try {
            host.cancelNotification(SURFACE_TOKEN, id)
            lastError = null
            lastErrorStatus = null
            lastOperation = "Cancelled '$id'"
            record("cancelNotification", id, "OK")
            onChanged?.invoke()
            true
        } catch (e: WireCodec.DirectException) {
            recordFailure("cancelNotification", e.statusCode(), e.message ?: "DirectException")
            false
        } catch (e: Exception) {
            recordFailure("cancelNotification", WireCodec.ModStatus.INTERNAL_ERROR.code, e.message ?: "Error")
            false
        }
    }

    fun cancelAll(): Boolean {
        return try {
            host.cancelAll(SURFACE_TOKEN)
            lastError = null
            lastErrorStatus = null
            lastOperation = "Cancelled all notifications"
            record("cancelAll", "cleared", "OK")
            onChanged?.invoke()
            true
        } catch (e: WireCodec.DirectException) {
            recordFailure("cancelAll", e.statusCode(), e.message ?: "DirectException")
            false
        } catch (e: Exception) {
            recordFailure("cancelAll", WireCodec.ModStatus.INTERNAL_ERROR.code, e.message ?: "Error")
            false
        }
    }

    fun pollEvents(): List<NotificationEventRecord> {
        return try {
            val drained = host.pollEvents(SURFACE_TOKEN)
            for (rec in drained) {
                if (_polledRecords.size >= NvNotificationsPolicy.MAX_NOTIFICATION_PENDING_EVENTS) {
                    _polledRecords.removeLast()
                }
                _polledRecords.addFirst(rec)
            }
            lastError = null
            lastErrorStatus = null
            lastOperation = "pollEvents: drained ${drained.size}"
            record("pollEvents", "count=${drained.size}", "OK")
            onChanged?.invoke()
            drained
        } catch (e: WireCodec.DirectException) {
            recordFailure("pollEvents", e.statusCode(), e.message ?: "DirectException")
            emptyList()
        } catch (e: Exception) {
            recordFailure("pollEvents", WireCodec.ModStatus.INTERNAL_ERROR.code, e.message ?: "Error")
            emptyList()
        }
    }

    fun runValidationProbe(probe: ValidationProbe): Int {
        return try {
            host.scheduleOrShow(SURFACE_TOKEN, probe.buildRequest())
            lastErrorStatus = WireCodec.ModStatus.OK.code
            lastError = "Probe ${probe.label} unexpectedly succeeded"
            lastOperation = "Probe Failed: ${probe.label}"
            record("probe", "${probe.label} -> unexpectedly accepted", "FAIL")
            onChanged?.invoke()
            WireCodec.ModStatus.OK.code
        } catch (e: WireCodec.DirectException) {
            val code = e.statusCode()
            lastErrorStatus = code
            if (code == WireCodec.ModStatus.INVALID_ARG.code) {
                lastError = null
                lastOperation = "Probe Rejected (${probe.label}: INVALID_ARG)"
                record("probe", "${probe.label} -> INVALID_ARG ($code)", "PASS")
            } else {
                lastError = "Probe ${probe.label} returned unexpected status=$code"
                lastOperation = "Probe Unexpected ($code)"
                record("probe", "${probe.label} -> status=$code", "FAIL")
            }
            onChanged?.invoke()
            code
        }
    }

    fun clearLog() {
        _events.clear()
        _polledRecords.clear()
        lastError = null
        lastErrorStatus = null
        lastOperation = "Cleared log"
        onChanged?.invoke()
    }

    fun dispose() {
        onChanged = null
        host.setListener(null)
        host.attachActivity(null)
        host.dispose()
    }

    private fun recordFailure(action: String, code: Int, message: String) {
        lastErrorStatus = code
        lastError = "status=$code ($message)"
        lastOperation = "$action Failed ($code)"
        record(action, "status=$code: $message", "ERR($code)")
        onChanged?.invoke()
    }

    private fun record(action: String, detail: String, status: String) {
        if (_events.size >= MAX_LOG_ENTRIES) {
            _events.removeLast()
        }
        _events.addFirst(LogEntry(nextSeq++, action, detail, status))
    }

    companion object {
        private const val SURFACE_TOKEN = 1L
        private const val MAX_LOG_ENTRIES = 40
    }
}
