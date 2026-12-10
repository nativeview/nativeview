package io.github.nativeview.notifications.showcase

import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NotificationAction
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
            actions = (1..(NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS + 1)).map {
                NotificationAction(id = "act-$it", label = "Act $it")
            },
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
    private val stateLock = Any()
    private val _events = ArrayDeque<LogEntry>()
    private val _polledRecords = ArrayDeque<NotificationEventRecord>()
    private var nextSeq = 1
    private var nextRequestId = 1L
    private var disposed = false

    private var _onChanged: (() -> Unit)? = null
    var onChanged: (() -> Unit)?
        get() = synchronized(stateLock) { _onChanged }
        set(value) {
            synchronized(stateLock) {
                _onChanged = if (disposed) null else value
            }
        }

    private var _permission: NotificationPermission = NotificationPermission.NotDetermined
    val permission: NotificationPermission
        get() = synchronized(stateLock) { _permission }

    private var _urgency: NotificationUrgency = NotificationUrgency.Normal
    var urgency: NotificationUrgency
        get() = synchronized(stateLock) { _urgency }
        set(value) = synchronized(stateLock) { _urgency = value }

    private var _silent: Boolean = false
    var silent: Boolean
        get() = synchronized(stateLock) { _silent }
        set(value) = synchronized(stateLock) { _silent = value }

    private var _lastPostedId: String = "nv-demo-1"
    var lastPostedId: String
        get() = synchronized(stateLock) { _lastPostedId }
        set(value) = synchronized(stateLock) { _lastPostedId = value }

    private var _postedCount: Int = 0
    val postedCount: Int
        get() = synchronized(stateLock) { _postedCount }

    private var _pushWakeCount: Int = 0
    val pushWakeCount: Int
        get() = synchronized(stateLock) { _pushWakeCount }

    private var _lastOperation: String = "Ready"
    val lastOperation: String
        get() = synchronized(stateLock) { _lastOperation }

    private var _lastError: String? = null
    val lastError: String?
        get() = synchronized(stateLock) { _lastError }

    private var _lastErrorStatus: Int? = null
    val lastErrorStatus: Int?
        get() = synchronized(stateLock) { _lastErrorStatus }

    val events: List<LogEntry>
        get() = synchronized(stateLock) { _events.toList() }

    val polledRecords: List<NotificationEventRecord>
        get() = synchronized(stateLock) { _polledRecords.toList() }

    init {
        host.setListener(
            NativeNotificationsHost.EventListener { rec ->
                val shouldNotify = synchronized(stateLock) {
                    if (disposed) {
                        false
                    } else {
                        _pushWakeCount += 1
                        recordLocked(
                            "push",
                            "kind=${rec.kind} id=${rec.id} action=${rec.actionId ?: rec.actionIndex}",
                            "EVENT",
                        )
                        true
                    }
                }
                if (shouldNotify) notifyChanged()
            },
        )
        refreshPermission()
    }

    fun refreshPermission(): NotificationPermission {
        return try {
            val perm = host.checkPermission(SURFACE_TOKEN)
            synchronized(stateLock) {
                _permission = perm
                _lastError = null
                _lastErrorStatus = null
                _lastOperation = "checkPermission: ${perm.name}"
                recordLocked("checkPermission", perm.name, "OK")
            }
            notifyChanged()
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
        val reqId = synchronized(stateLock) {
            if (disposed) return
            nextRequestId++
        }
        host.requestPermission(SURFACE_TOKEN, reqId) { status, perm ->
            val shouldNotify = synchronized(stateLock) {
                if (disposed) {
                    false
                } else {
                    if (status == WireCodec.ModStatus.OK.code && perm != null) {
                        _permission = perm
                        _lastError = null
                        _lastErrorStatus = null
                        _lastOperation = "requestPermission: ${perm.name}"
                        recordLocked("requestPermission", perm.name, "OK")
                    } else {
                        _lastErrorStatus = status
                        _lastError = "requestPermission failed: status=$status"
                        _lastOperation = "requestPermission Failed ($status)"
                        recordLocked("requestPermission", "status=$status", "ERR($status)")
                    }
                    true
                }
            }
            if (shouldNotify) notifyChanged()
        }
    }

    fun postNotification(
        id: String,
        title: String,
        body: String,
        subtitle: String? = "NativeView Android",
        tag: String? = "showcase",
        actions: List<NotificationAction> = listOf(
            NotificationAction(id = "reply", label = "Reply", foreground = true),
            NotificationAction(id = "snooze", label = "Snooze"),
        ),
    ): Boolean {
        val (currentUrgency, currentSilent) = synchronized(stateLock) { _urgency to _silent }
        val request = NotificationRequest(
            id = id,
            title = title,
            body = body,
            subtitle = subtitle,
            tag = tag,
            urgency = currentUrgency,
            silent = currentSilent,
            actions = actions,
        )
        return try {
            host.scheduleOrShow(SURFACE_TOKEN, request)
            synchronized(stateLock) {
                _lastPostedId = id
                _postedCount += 1
                _lastError = null
                _lastErrorStatus = null
                _lastOperation = "Posted '$id' (${currentUrgency.name}, silent=$currentSilent)"
                recordLocked("scheduleOrShow", "id=$id actions=${actions.size}", "OK")
            }
            notifyChanged()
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
            synchronized(stateLock) {
                _lastError = null
                _lastErrorStatus = null
                _lastOperation = "Cancelled '$id'"
                recordLocked("cancelNotification", id, "OK")
            }
            notifyChanged()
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
            synchronized(stateLock) {
                _lastError = null
                _lastErrorStatus = null
                _lastOperation = "Cancelled all notifications"
                recordLocked("cancelAll", "cleared", "OK")
            }
            notifyChanged()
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
            synchronized(stateLock) {
                for (rec in drained) {
                    if (_polledRecords.size >= NvNotificationsPolicy.MAX_NOTIFICATION_PENDING_EVENTS) {
                        _polledRecords.removeLast()
                    }
                    _polledRecords.addFirst(rec)
                }
                _lastError = null
                _lastErrorStatus = null
                _lastOperation = "pollEvents: drained ${drained.size}"
                recordLocked("pollEvents", "count=${drained.size}", "OK")
            }
            notifyChanged()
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
            synchronized(stateLock) {
                _lastErrorStatus = WireCodec.ModStatus.OK.code
                _lastError = "Probe ${probe.label} unexpectedly succeeded"
                _lastOperation = "Probe Failed: ${probe.label}"
                recordLocked("probe", "${probe.label} -> unexpectedly accepted", "FAIL")
            }
            notifyChanged()
            WireCodec.ModStatus.OK.code
        } catch (e: WireCodec.DirectException) {
            val code = e.statusCode()
            synchronized(stateLock) {
                _lastErrorStatus = code
                if (code == WireCodec.ModStatus.INVALID_ARG.code) {
                    _lastError = null
                    _lastOperation = "Probe Rejected (${probe.label}: INVALID_ARG)"
                    recordLocked("probe", "${probe.label} -> INVALID_ARG ($code)", "PASS")
                } else {
                    _lastError = "Probe ${probe.label} returned unexpected status=$code"
                    _lastOperation = "Probe Unexpected ($code)"
                    recordLocked("probe", "${probe.label} -> status=$code", "FAIL")
                }
            }
            notifyChanged()
            code
        }
    }

    fun clearLog() {
        synchronized(stateLock) {
            _events.clear()
            _polledRecords.clear()
            _lastError = null
            _lastErrorStatus = null
            _lastOperation = "Cleared log"
        }
        notifyChanged()
    }

    fun dispose() {
        synchronized(stateLock) {
            disposed = true
            _onChanged = null
        }
        host.setListener(null)
        host.attachActivity(null)
        host.dispose()
    }

    private fun notifyChanged() {
        val cb = synchronized(stateLock) { if (disposed) null else _onChanged }
        cb?.invoke()
    }

    private fun recordFailure(action: String, code: Int, message: String) {
        synchronized(stateLock) {
            _lastErrorStatus = code
            _lastError = "status=$code ($message)"
            _lastOperation = "$action Failed ($code)"
            recordLocked(action, "status=$code: $message", "ERR($code)")
        }
        notifyChanged()
    }

    private fun recordLocked(action: String, detail: String, status: String) {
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
