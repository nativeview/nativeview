package io.github.nativeview.notifications.showcase

import android.content.Intent
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NotificationAction
import io.github.nativeview.hybrid.NotificationActionKind
import io.github.nativeview.hybrid.NotificationChannelSpec
import io.github.nativeview.hybrid.NotificationDataEntry
import io.github.nativeview.hybrid.NotificationEventRecord
import io.github.nativeview.hybrid.NotificationPermission
import io.github.nativeview.hybrid.NotificationRequest
import io.github.nativeview.hybrid.NotificationTrigger
import io.github.nativeview.hybrid.NotificationTriggerKind
import io.github.nativeview.hybrid.NotificationUrgency
import io.github.nativeview.hybrid.NotificationsCapabilities
import io.github.nativeview.hybrid.PendingNotificationInfo
import io.github.nativeview.notifications.AndroidNotificationsHost
import io.github.nativeview.notifications.NotificationEvents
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

    private var _capabilities: NotificationsCapabilities? = null
    /** Last capabilities readout ([loadCapabilities]); `null` until loaded. */
    val capabilities: NotificationsCapabilities?
        get() = synchronized(stateLock) { _capabilities }

    val events: List<LogEntry>
        get() = synchronized(stateLock) { _events.toList() }

    val polledRecords: List<NotificationEventRecord>
        get() = synchronized(stateLock) { _polledRecords.toList() }

    init {
        host.setListener(
            NotificationEvents.Listener { rec ->
                val shouldNotify = synchronized(stateLock) {
                    if (!disposed) {
                        _pushWakeCount += 1
                        val reply = rec.replyText?.let { " reply=\"$it\"" } ?: ""
                        recordLocked(
                            "push",
                            "kind=${rec.kind} id=${rec.id} action=${rec.actionId ?: rec.actionIndex}$reply",
                            "EVENT",
                        )
                    }
                    !disposed
                }
                if (shouldNotify) notifyChanged()
            },
        )
        refreshPermission()
    }

    fun refreshPermission(): NotificationPermission =
        perform("checkPermission", { host.checkPermission(SURFACE_TOKEN).also { synchronized(stateLock) { _permission = it } } }) {
            it.name
        } ?: permission

    fun requestPermission() {
        val reqId = synchronized(stateLock) {
            if (disposed) return
            nextRequestId++
        }
        host.requestPermission(SURFACE_TOKEN, reqId) { status, perm ->
            if (status == WireCodec.ModStatus.OK.code && perm != null) {
                perform("requestPermission", { perm.also { synchronized(stateLock) { _permission = it } } }) { it.name }
            } else {
                recordFailure("requestPermission", status, "status=$status")
            }
        }
    }

    fun postNotification(
        id: String,
        title: String,
        body: String,
        subtitle: String? = "NativeView Android",
        tag: String? = "showcase",
        actions: List<NotificationAction> = listOf(
            NotificationAction(id = "open", label = "Open", foreground = true),
            NotificationAction(id = "snooze", label = "Snooze"),
        ),
    ): Boolean {
        val (currentUrgency, currentSilent) = synchronized(stateLock) { _urgency to _silent }
        return show(
            "scheduleOrShow",
            NotificationRequest(
                id = id,
                title = title,
                body = body,
                subtitle = subtitle,
                tag = tag,
                urgency = currentUrgency,
                silent = currentSilent,
                actions = actions,
            ),
        )
    }

    /** Inline-reply conversation demo on the app's "Chats" channel with a deep link and metadata. */
    fun postReplyDemo(): Boolean = upsertChatChannel() && show(
        "replyDemo",
        NotificationRequest(
            id = "nv-chat-1",
            title = "Ada Lovelace",
            body = "Are we still on for lunch?",
            channelId = CHAT_CHANNEL,
            url = "nvshowcase://chat/ada",
            badge = 1,
            data = listOf(NotificationDataEntry(key = "thread", value = "ada")),
            actions = listOf(
                NotificationAction(
                    id = "reply",
                    label = "Reply",
                    kind = NotificationActionKind.TextInput,
                    inputPlaceholder = "Write a reply",
                    submitLabel = "Send",
                ),
                NotificationAction(id = "open", label = "Open chat", foreground = true),
                NotificationAction(id = "mute", label = "Mute"),
            ),
        ),
    )

    fun scheduleIn(seconds: Long, exact: Boolean = true): Boolean = show(
        "schedule",
        NotificationRequest(
            id = "nv-scheduled-$seconds",
            title = "Reminder",
            body = "Scheduled $seconds s ago via AlarmManager",
            trigger = NotificationTrigger(kind = NotificationTriggerKind.DelaySeconds, valueI64 = seconds, exact = exact),
        ),
    )

    fun scheduleDaily(hour: Int, minute: Int): Boolean = show(
        "scheduleDaily",
        NotificationRequest(
            id = "nv-daily",
            title = "Daily summary",
            body = "Repeats every day at %02d:%02d".format(hour, minute),
            trigger = NotificationTrigger(kind = NotificationTriggerKind.CalendarDaily, hour = hour, minute = minute, repeats = true),
        ),
    )

    fun upsertChatChannel(): Boolean = perform("upsertChannel", {
        host.upsertChannel(
            SURFACE_TOKEN,
            NotificationChannelSpec(
                id = CHAT_CHANNEL,
                name = "Chats",
                description = "Direct messages",
                urgency = NotificationUrgency.Critical,
                vibration = true,
                showBadge = true,
                groupId = "social",
            ),
        )
    }) { CHAT_CHANNEL } != null

    fun listPending(): List<PendingNotificationInfo> =
        perform("listPending", { host.listPending(SURFACE_TOKEN) }) { list ->
            list.joinToString { "${it.id}@${it.nextFireUnixMs}${if (it.repeats) "↻" else ""}" }.ifEmpty { "none" }
        } ?: emptyList()

    fun listDelivered(): List<String> =
        perform("listDelivered", { host.listDelivered(SURFACE_TOKEN) }) { it.joinToString().ifEmpty { "none" } }
            ?: emptyList()

    fun setBadge(count: Int?): Boolean =
        perform("setBadgeCount", { host.setBadgeCount(SURFACE_TOKEN, count) }) { "${count ?: "cleared"}" } != null

    /** Reads the live capabilities (push support follows the installed push transport). */
    fun loadCapabilities(): NotificationsCapabilities? =
        perform("capabilities", {
            host.capabilities(SURFACE_TOKEN).also { synchronized(stateLock) { _capabilities = it } }
        }) { "push=${it.pushTransport.name} maxActions=${it.maxActions}" }

    /** Forwards the launch Activity's intent; a notification tap is dispatched exactly once. */
    fun handleLaunchIntent(intent: Intent?): Boolean = host.handleLaunchIntent(intent)

    fun cancelById(id: String): Boolean =
        perform("cancelNotification", { host.cancelNotification(SURFACE_TOKEN, id) }) { id } != null

    fun cancelAll(): Boolean = perform("cancelAll", { host.cancelAll(SURFACE_TOKEN) }) { "cleared" } != null

    fun pollEvents(): List<NotificationEventRecord> =
        perform("pollEvents", {
            host.pollEvents(SURFACE_TOKEN).also { drained ->
                synchronized(stateLock) {
                    for (rec in drained) {
                        if (_polledRecords.size >= NvNotificationsPolicy.MAX_NOTIFICATION_PENDING_EVENTS) {
                            _polledRecords.removeLast()
                        }
                        _polledRecords.addFirst(rec)
                    }
                }
            }
        }) { "count=${it.size}" } ?: emptyList()

    fun runValidationProbe(probe: ValidationProbe): Int {
        val code = try {
            host.scheduleOrShow(SURFACE_TOKEN, probe.buildRequest())
            WireCodec.ModStatus.OK.code
        } catch (e: WireCodec.DirectException) {
            e.statusCode()
        }
        val pass = code == WireCodec.ModStatus.INVALID_ARG.code
        synchronized(stateLock) {
            _lastErrorStatus = code
            _lastError = if (pass) null else "Probe ${probe.label} returned unexpected status=$code"
            _lastOperation = if (pass) "Probe Rejected (${probe.label}: INVALID_ARG)" else "Probe Failed: ${probe.label}"
            recordLocked("probe", "${probe.label} -> status=$code", if (pass) "PASS" else "FAIL")
        }
        notifyChanged()
        return code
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

    private fun show(action: String, request: NotificationRequest): Boolean = perform(action, {
        host.scheduleOrShow(SURFACE_TOKEN, request)
        synchronized(stateLock) {
            _lastPostedId = request.id
            _postedCount += 1
        }
    }) {
        val schedule = request.trigger?.let { " trigger=${it.kind.name}" } ?: ""
        "id=${request.id} actions=${request.actions.size}$schedule"
    } != null

    /** Runs one host call, logging OK / `ERR(status)` uniformly; returns `null` on failure. */
    private fun <T> perform(action: String, block: () -> T, describe: (T) -> String): T? {
        val value = try {
            block()
        } catch (e: WireCodec.DirectException) {
            recordFailure(action, e.statusCode(), e.message ?: "DirectException")
            return null
        } catch (e: Exception) {
            recordFailure(action, WireCodec.ModStatus.INTERNAL_ERROR.code, e.message ?: "Error")
            return null
        }
        val detail = describe(value)
        synchronized(stateLock) {
            _lastError = null
            _lastErrorStatus = null
            _lastOperation = "$action: $detail"
            recordLocked(action, detail, "OK")
        }
        notifyChanged()
        return value
    }

    private fun notifyChanged() {
        val cb = synchronized(stateLock) { if (disposed) null else _onChanged }
        cb?.invoke()
    }

    private fun recordFailure(action: String, code: Int, message: String) {
        synchronized(stateLock) {
            if (disposed) return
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
        /** One line per supported / unsupported group plus the limits and push transport. */
        fun describe(caps: NotificationsCapabilities): String {
            val flags = listOf(
                "scheduling" to caps.supportsScheduling,
                "repeating" to caps.supportsRepeatingSchedule,
                "actions" to caps.supportsActionButtons,
                "inlineReply" to caps.supportsInlineReply,
                "channels" to caps.supportsChannels,
                "attachments" to caps.supportsAttachments,
                "badge" to caps.supportsAppBadge,
                "remotePush" to caps.supportsRemotePush,
                "silentPush" to caps.supportsSilentPush,
                "foregroundPolicy" to caps.supportsForegroundPolicy,
            )
            val (yes, no) = flags.partition { it.second }
            return "supported: ${yes.joinToString(" ") { it.first }.ifEmpty { "-" }}\n" +
                "unsupported: ${no.joinToString(" ") { it.first }.ifEmpty { "-" }}\n" +
                "maxActions=${caps.maxActions} maxAttachments=${caps.maxAttachments} push=${caps.pushTransport.name}"
        }

        private const val SURFACE_TOKEN = 1L
        private const val MAX_LOG_ENTRIES = 40
        const val CHAT_CHANNEL = "nv-showcase-chats"
    }
}
