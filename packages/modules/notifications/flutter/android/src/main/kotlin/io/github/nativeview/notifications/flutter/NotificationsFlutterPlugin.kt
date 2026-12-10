package io.github.nativeview.notifications.flutter

import android.app.Activity
import android.os.Handler
import android.os.Looper
import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.flutter.embedding.engine.plugins.activity.ActivityAware
import io.flutter.embedding.engine.plugins.activity.ActivityPluginBinding
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.flutter.plugin.common.PluginRegistry
import io.github.nativeview.host.WireCodec
import io.github.nativeview.notifications.NativeNotificationsHost
import io.github.nativeview.notifications.NotificationValidator
import io.github.nativeview.notifications.generated.NvNotificationsPolicy
import java.lang.ref.WeakReference
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger

/**
 * Native Android Flutter plugin bridging `io.github.nativeview.notifications/host` directly onto
 * [NativeNotificationsHost] (`NotificationManager`, `NotificationChannel`, `POST_NOTIFICATIONS`,
 * and `NotificationActionReceiver`) with zero duplicated OS notification or validation logic.
 */
class NotificationsFlutterPlugin(
    private val hostFactory: ((android.content.Context) -> NativeNotificationsHost)? = null,
) : FlutterPlugin,
    MethodChannel.MethodCallHandler,
    ActivityAware,
    PluginRegistry.RequestPermissionsResultListener {

    constructor() : this(hostFactory = null)

    private var channel: MethodChannel? = null
    private var nativeHost: NativeNotificationsHost? = null
    private var activityBinding: ActivityPluginBinding? = null
    private var activityRef: WeakReference<Activity>? = null
    private val mainLooper: Looper = Looper.getMainLooper()
    private val mainHandler: Handler = Handler(mainLooper)

    @Volatile
    private var detached: Boolean = true

    private val permLock = Any()
    private val pendingPermResults = HashMap<Int, PendingPermission>()
    private val nextRequestCode = AtomicInteger(REQUEST_CODE_BASE)

    private class PendingPermission(
        val result: MethodChannel.Result,
    ) {
        val replied = AtomicBoolean(false)
    }

    private fun replyOnMain(action: () -> Unit) {
        if (Looper.myLooper() == mainLooper) {
            action()
        } else {
            mainHandler.post(action)
        }
    }

    private fun drainAndFailPendingPermissions(
        host: NativeNotificationsHost?,
        statusCode: Int,
        message: String,
    ) {
        val pending: List<Pair<Int, PendingPermission>>
        synchronized(permLock) {
            pending = pendingPermResults.entries.map { it.key to it.value }
            pendingPermResults.clear()
        }
        for ((reqCode, entry) in pending) {
            host?.cancelPermissionRequest(reqCode)
            if (entry.replied.compareAndSet(false, true)) {
                replyOnMain {
                    entry.result.error("NV_$statusCode", message, null)
                }
            }
        }
    }

    override fun onAttachedToEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        val ctx = binding.applicationContext
        nativeHost = hostFactory?.invoke(ctx) ?: NativeNotificationsHost(ctx)
        detached = false
        channel = MethodChannel(binding.binaryMessenger, CHANNEL_NAME).also {
            it.setMethodCallHandler(this)
        }
    }

    override fun onDetachedFromEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        detached = true
        channel?.setMethodCallHandler(null)
        channel = null

        val host = nativeHost
        drainAndFailPendingPermissions(
            host,
            WireCodec.ModStatus.NULL_HANDLE.code,
            "Notifications plugin detached",
        )
        host?.dispose()
        nativeHost = null
    }

    override fun onAttachedToActivity(binding: ActivityPluginBinding) {
        activityBinding = binding
        activityRef = WeakReference(binding.activity)
        binding.addRequestPermissionsResultListener(this)
    }

    override fun onDetachedFromActivityForConfigChanges() {
        activityBinding?.removeRequestPermissionsResultListener(this)
        activityBinding = null
        activityRef = null
    }

    override fun onReattachedToActivityForConfigChanges(binding: ActivityPluginBinding) {
        onAttachedToActivity(binding)
    }

    override fun onDetachedFromActivity() {
        onDetachedFromActivityForConfigChanges()
        drainAndFailPendingPermissions(
            nativeHost,
            WireCodec.ModStatus.CANCELLED.code,
            "Activity detached while requesting notification permission",
        )
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ): Boolean {
        val handled = synchronized(permLock) { pendingPermResults.containsKey(requestCode) }
        if (!handled) return false
        nativeHost?.onRequestPermissionsResult(requestCode, permissions, grantResults)
        return true
    }

    override fun onMethodCall(call: MethodCall, result: MethodChannel.Result) {
        val host = if (detached) null else nativeHost
        if (host == null) {
            replyOnMain {
                result.error(
                    "NV_${WireCodec.ModStatus.NULL_HANDLE.code}",
                    "Notifications plugin detached",
                    null,
                )
            }
            return
        }

        if (call.method == "requestPermission") {
            handleRequestPermission(host, result)
            return
        }

        try {
            when (call.method) {
                "checkPermission" -> {
                    result.success(host.checkPermission(activityRef?.get()))
                }
                "scheduleOrShow" -> handleScheduleOrShow(host, call, result)
                "cancelNotification" -> handleCancelNotification(host, call, result)
                "cancelAll" -> {
                    requireOk(host.cancelAll(), "cancelAll failed")
                    result.success(null)
                }
                "pollEvents" -> {
                    val events = host.pollEvents()
                    val out = ArrayList<Map<String, Any?>>(events.size)
                    for (rec in events) {
                        val item = HashMap<String, Any?>(4)
                        item["kind"] = rec.kind
                        item["id"] = rec.id
                        item["actionIndex"] = rec.actionIndex
                        if (rec.actionId != null) item["actionId"] = rec.actionId
                        out.add(item)
                    }
                    result.success(out)
                }
                else -> result.notImplemented()
            }
        } catch (e: WireCodec.DirectException) {
            result.error("NV_${e.statusCode()}", e.message, null)
        } catch (e: Throwable) {
            result.error(
                "NV_${WireCodec.ModStatus.INTERNAL_ERROR.code}",
                e.message ?: "notifications operation failed",
                null,
            )
        }
    }

    private fun handleRequestPermission(
        host: NativeNotificationsHost,
        result: MethodChannel.Result,
    ) {
        val reqCode = allocateRequestCode()
        val pending = PendingPermission(result)
        val callLock = Any()
        var inCall = true
        var syncPerm: Int? = null

        synchronized(permLock) {
            pendingPermResults[reqCode] = pending
        }

        val callback = NativeNotificationsHost.PermissionCallback { perm ->
            val defer = synchronized(callLock) {
                if (inCall) {
                    syncPerm = perm
                    true
                } else {
                    false
                }
            }
            if (defer) return@PermissionCallback
            val removed = synchronized(permLock) { pendingPermResults.remove(reqCode) }
            if (removed != null && !detached && pending.replied.compareAndSet(false, true)) {
                replyOnMain {
                    result.success(perm)
                }
            }
        }

        val status = try {
            host.requestPermission(activityRef?.get(), reqCode, callback)
        } catch (e: WireCodec.DirectException) {
            synchronized(callLock) { inCall = false }
            synchronized(permLock) { pendingPermResults.remove(reqCode) }
            host.cancelPermissionRequest(reqCode)
            if (pending.replied.compareAndSet(false, true)) {
                replyOnMain {
                    result.error("NV_${e.statusCode()}", e.message, null)
                }
            }
            return
        } catch (e: Throwable) {
            synchronized(callLock) { inCall = false }
            synchronized(permLock) { pendingPermResults.remove(reqCode) }
            host.cancelPermissionRequest(reqCode)
            if (pending.replied.compareAndSet(false, true)) {
                replyOnMain {
                    result.error(
                        "NV_${WireCodec.ModStatus.INTERNAL_ERROR.code}",
                        e.message ?: "notifications requestPermission failed",
                        null,
                    )
                }
            }
            return
        }

        val immediatePerm = synchronized(callLock) {
            inCall = false
            syncPerm
        }

        if (status != NativeNotificationsHost.STATUS_OK) {
            synchronized(permLock) { pendingPermResults.remove(reqCode) }
            host.cancelPermissionRequest(reqCode)
            if (pending.replied.compareAndSet(false, true)) {
                replyOnMain {
                    result.error("NV_$status", "requestPermission failed (status=$status)", null)
                }
            }
            return
        }

        if (immediatePerm != null) {
            synchronized(permLock) { pendingPermResults.remove(reqCode) }
            if (pending.replied.compareAndSet(false, true)) {
                replyOnMain {
                    result.success(immediatePerm)
                }
            }
        }
    }

    private fun handleScheduleOrShow(
        host: NativeNotificationsHost,
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val id = call.argument<Any?>("id") as? String
            ?: throw invalidArg("scheduleOrShow requires string argument 'id'")
        val title = call.argument<Any?>("title") as? String
            ?: throw invalidArg("scheduleOrShow requires string argument 'title'")

        val rawBody = call.argument<Any?>("body")
        val body = when (rawBody) {
            null -> ""
            is String -> rawBody
            else -> throw invalidArg("notification body must be a string")
        }

        val rawSubtitle = call.argument<Any?>("subtitle")
        val subtitle = when (rawSubtitle) {
            null -> null
            is String -> rawSubtitle
            else -> throw invalidArg("notification subtitle must be a string or null")
        }

        val rawTag = call.argument<Any?>("tag")
        val tag = when (rawTag) {
            null -> null
            is String -> rawTag
            else -> throw invalidArg("notification tag must be a string or null")
        }

        val rawUrgency = call.argument<Any?>("urgency")
        val urgency = when (rawUrgency) {
            null -> NativeNotificationsHost.URGENCY_NORMAL
            is Int, is Long -> {
                val u = (rawUrgency as Number).toLong()
                if (u < NativeNotificationsHost.URGENCY_LOW || u > NativeNotificationsHost.URGENCY_CRITICAL) {
                    throw invalidArg("notification urgency out of range")
                }
                u.toInt()
            }
            else -> throw invalidArg("notification urgency must be an integer")
        }

        val rawSilent = call.argument<Any?>("silent")
        val silent = when (rawSilent) {
            null -> false
            is Boolean -> rawSilent
            else -> throw invalidArg("notification silent must be a boolean")
        }

        val rawActions = call.argument<Any?>("actions")
        val actions = when (rawActions) {
            null -> emptyList()
            is List<*> -> {
                if (rawActions.size > NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS) {
                    throw invalidArg("notification actions exceeded policy cap")
                }
                rawActions.map(::decodeAction)
            }
            else -> throw invalidArg("notification actions must be a list of maps")
        }

        val clean = NotificationValidator.validateAndSanitize(
            id,
            title,
            body,
            subtitle,
            tag,
            actions,
        ) ?: throw invalidArg("invalid notification request")

        val status = host.scheduleOrShow(
            clean.id,
            clean.title,
            clean.body,
            clean.subtitle,
            clean.tag,
            urgency,
            silent,
            clean.actions,
        )
        requireOk(status, "scheduleOrShow failed")
        result.success(null)
    }

    private fun handleCancelNotification(
        host: NativeNotificationsHost,
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val id = call.argument<Any?>("id") as? String
            ?: throw invalidArg("cancelNotification requires string argument 'id'")
        if (!NotificationValidator.isValidId(id)) {
            throw invalidArg("invalid notification id")
        }
        requireOk(host.cancel(id), "cancelNotification failed")
        result.success(null)
    }

    private fun allocateRequestCode(): Int {
        while (true) {
            val cur = nextRequestCode.get()
            val next = if (cur >= REQUEST_CODE_MAX) REQUEST_CODE_BASE else cur + 1
            if (nextRequestCode.compareAndSet(cur, next)) return cur
        }
    }

    companion object {
        const val CHANNEL_NAME = "io.github.nativeview.notifications/host"
        private const val REQUEST_CODE_BASE = 0x4E50
        private const val REQUEST_CODE_MAX = 0x7EFF

        private fun invalidArg(message: String) =
            WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, message)

        /**
         * Decodes one `actions` entry `{id, label, kind, destructive, foreground, inputPlaceholder,
         * submitLabel}`; value validation happens in [NotificationValidator.validateAndSanitize].
         */
        private fun decodeAction(raw: Any?): NotificationValidator.Action {
            val map = raw as? Map<*, *> ?: throw invalidArg("notification action must be a map")
            fun optString(key: String): String? = when (val v = map[key]) {
                null -> null
                is String -> v
                else -> throw invalidArg("notification action '$key' must be a string or null")
            }
            fun optBool(key: String): Boolean = when (val v = map[key]) {
                null -> false
                is Boolean -> v
                else -> throw invalidArg("notification action '$key' must be a boolean")
            }
            val id = map["id"] as? String ?: throw invalidArg("notification action requires string 'id'")
            val label = map["label"] as? String
                ?: throw invalidArg("notification action requires string 'label'")
            val kind = when (val k = map["kind"]) {
                null -> NotificationValidator.ACTION_KIND_BUTTON
                is Int, is Long -> (k as Number).toLong().let {
                    if (it != NotificationValidator.ACTION_KIND_BUTTON.toLong() &&
                        it != NotificationValidator.ACTION_KIND_TEXT_INPUT.toLong()
                    ) {
                        throw invalidArg("notification action kind out of range")
                    }
                    it.toInt()
                }
                else -> throw invalidArg("notification action 'kind' must be an integer")
            }
            return NotificationValidator.Action(
                id,
                label,
                kind,
                optBool("destructive"),
                optBool("foreground"),
                optString("inputPlaceholder"),
                optString("submitLabel"),
            )
        }

        private fun requireOk(status: Int, message: String) {
            if (status != NativeNotificationsHost.STATUS_OK) {
                throw WireCodec.DirectException(status, "$message (status=$status)")
            }
        }
    }
}
