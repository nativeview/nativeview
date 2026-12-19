package io.github.nativeview.notifications.flutter

import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.flutter.embedding.engine.plugins.activity.ActivityAware
import io.flutter.embedding.engine.plugins.activity.ActivityPluginBinding
import io.flutter.plugin.common.EventChannel
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.flutter.plugin.common.PluginRegistry
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.ForegroundPresentation
import io.github.nativeview.hybrid.NotificationChannelSpec
import io.github.nativeview.hybrid.NotificationRequest
import io.github.nativeview.hybrid.PushRegisterConfig
import io.github.nativeview.notifications.AndroidNotificationsHost
import java.util.concurrent.Executor
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

/**
 * Android Flutter plugin bridging `io.github.nativeview.notifications/host` (methods) and
 * `io.github.nativeview.notifications/events` (push events) onto [AndroidNotificationsHost], the
 * same v2 host the Direct-FFI runtime uses. Spec structs cross the channel as their generated wire
 * encoding; validation, sanitization, and OS calls all live in the host.
 *
 * Notification taps that launch or resume the Activity are dispatched as `clicked` events.
 */
class NotificationsFlutterPlugin(
    private val hostFactory: ((Context, Executor) -> AndroidNotificationsHost)? = null,
) : FlutterPlugin,
    MethodChannel.MethodCallHandler,
    ActivityAware,
    PluginRegistry.RequestPermissionsResultListener,
    PluginRegistry.NewIntentListener {

    constructor() : this(hostFactory = null)

    private val mainLooper: Looper = Looper.getMainLooper()
    private val mainHandler = Handler(mainLooper)
    private val mainExecutor = Executor { onMain(it::run) }

    private var channel: MethodChannel? = null
    private var eventChannel: EventChannel? = null
    private var events: EventStream? = null
    private var activityBinding: ActivityPluginBinding? = null

    @Volatile
    private var host: AndroidNotificationsHost? = null

    /** Async calls awaiting a host callback, failed with `NULL_HANDLE` / `CANCELLED` on teardown. */
    private val pending = HashMap<Long, PendingReply>()
    private val nextRequestId = AtomicLong(1L)

    /** [needsActivity]: permission prompts, cancelled when the Activity goes away. */
    private class PendingReply(val result: MethodChannel.Result, val needsActivity: Boolean) {
        val replied = AtomicBoolean(false)
    }

    private fun onMain(action: () -> Unit) {
        if (Looper.myLooper() == mainLooper) action() else mainHandler.post(action)
    }

    override fun onAttachedToEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        val ctx = binding.applicationContext
        val created = hostFactory?.invoke(ctx, mainExecutor) ?: AndroidNotificationsHost(ctx, mainExecutor = mainExecutor)
        host = created
        events = EventStream(created, ::onMain)
        channel = MethodChannel(binding.binaryMessenger, CHANNEL_NAME).also { it.setMethodCallHandler(this) }
        eventChannel = EventChannel(binding.binaryMessenger, EventStream.CHANNEL_NAME).also {
            it.setStreamHandler(events)
        }
    }

    override fun onDetachedFromEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        // Engine teardown without a preceding Activity detach must not leak the binding listeners.
        onDetachedFromActivityForConfigChanges()
        channel?.setMethodCallHandler(null)
        eventChannel?.setStreamHandler(null)
        channel = null
        eventChannel = null
        events?.close()
        events = null
        val detachedHost = host
        host = null
        failPending(WireCodec.ModStatus.NULL_HANDLE, "Notifications plugin detached", null) { true }
        detachedHost?.dispose()
    }

    override fun onAttachedToActivity(binding: ActivityPluginBinding) {
        activityBinding = binding
        binding.addRequestPermissionsResultListener(this)
        binding.addOnNewIntentListener(this)
        host?.attachActivity(binding.activity)
        host?.handleLaunchIntent(binding.activity.intent)
    }

    override fun onDetachedFromActivityForConfigChanges() {
        activityBinding?.removeRequestPermissionsResultListener(this)
        activityBinding?.removeOnNewIntentListener(this)
        activityBinding = null
        host?.attachActivity(null)
    }

    override fun onReattachedToActivityForConfigChanges(binding: ActivityPluginBinding) {
        onAttachedToActivity(binding)
    }

    override fun onDetachedFromActivity() {
        onDetachedFromActivityForConfigChanges()
        failPending(WireCodec.ModStatus.CANCELLED, "Activity detached during a permission request", host) {
            it.needsActivity
        }
    }

    override fun onNewIntent(intent: Intent): Boolean = host?.handleLaunchIntent(intent) ?: false

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ): Boolean = host?.onRequestPermissionsResult(requestCode, permissions, grantResults) ?: false

    override fun onMethodCall(call: MethodCall, result: MethodChannel.Result) {
        val active = host
        if (active == null) {
            onMain { result.error(nvErrorCode(WireCodec.ModStatus.NULL_HANDLE.code), "Notifications plugin detached", null) }
            return
        }
        try {
            dispatch(active, call, result)
        } catch (e: DirectException) {
            result.error(nvErrorCode(e.statusCode()), e.message, null)
        } catch (e: RuntimeException) {
            result.error(
                nvErrorCode(WireCodec.ModStatus.INTERNAL_ERROR.code),
                e.message ?: "notifications ${call.method} failed",
                null,
            )
        }
    }

    private fun dispatch(host: AndroidNotificationsHost, call: MethodCall, result: MethodChannel.Result) {
        val args = call.arguments
        when (call.method) {
            "capabilities" -> result.success(encodeWire(host.capabilities(0L)::encodeWire))
            "checkPermission" -> result.success(host.checkPermission(0L).rawValue)
            "requestPermission" -> startAsync(result, needsActivity = true) { id, done ->
                host.requestPermission(0L, id) { status, perm -> done(status) { perm?.rawValue } }
            }
            "scheduleOrShow" -> {
                host.scheduleOrShow(0L, decodeWire(args, call.method, NotificationRequest::decodeWire))
                result.success(null)
            }
            "cancelNotification" -> {
                host.cancelNotification(0L, stringArg(args, call.method))
                result.success(null)
            }
            "cancelAll" -> {
                host.cancelAll(0L)
                result.success(null)
            }
            "cancelAllPackage" -> {
                host.cancelAllPackage(0L)
                result.success(null)
            }
            "listPending" -> result.success(host.listPending(0L).map { encodeWire(it::encodeWire) })
            "listDelivered" -> result.success(host.listDelivered(0L))
            "upsertChannel" -> {
                host.upsertChannel(0L, decodeWire(args, call.method, NotificationChannelSpec::decodeWire))
                result.success(null)
            }
            "deleteChannel" -> {
                host.deleteChannel(0L, stringArg(args, call.method))
                result.success(null)
            }
            "setBadgeCount" -> {
                host.setBadgeCount(0L, badgeArg(args))
                result.success(null)
            }
            "setForegroundPresentation" -> {
                host.setForegroundPresentation(0L, decodeWire(args, call.method, ForegroundPresentation::decodeWire))
                result.success(null)
            }
            "registerPush" -> {
                val config = decodeWire(args, call.method, PushRegisterConfig::decodeWire)
                startAsync(result, needsActivity = false) { id, done ->
                    host.registerPush(0L, id, config) { status, reg -> done(status) { reg?.let { encodeWire(it::encodeWire) } } }
                }
            }
            "unregisterPush" -> startAsync(result, needsActivity = false) { id, done ->
                host.unregisterPush(0L, id) { status -> done(status) { null } }
            }
            "currentPushRegistration" -> result.success(host.currentPushRegistration(0L)?.let { encodeWire(it::encodeWire) })
            "pollEvents" -> result.success(host.pollEvents(0L).map { encodeWire(it::encodeWire) })
            "pollPushMessages" -> result.success(host.pollPushMessages(0L).map { encodeWire(it::encodeWire) })
            else -> result.notImplemented()
        }
    }

    /**
     * Runs one host request tracked under a fresh request id. `done(status) { value }` replies
     * exactly once on the main thread: the value on `OK`, `NV_<status>` otherwise.
     */
    private fun startAsync(
        result: MethodChannel.Result,
        needsActivity: Boolean,
        start: (requestId: Long, done: (Int, () -> Any?) -> Unit) -> Unit,
    ) {
        val id = nextRequestId.getAndIncrement()
        val reply = PendingReply(result, needsActivity)
        synchronized(pending) { pending[id] = reply }
        /** Untracks [id] and replies once on the main thread; later completions are ignored. */
        fun finish(respond: (MethodChannel.Result) -> Unit) {
            synchronized(pending) { pending.remove(id) }
            if (reply.replied.compareAndSet(false, true)) onMain { respond(result) }
        }
        fun fail(e: Throwable) {
            val status = (e as? DirectException)?.statusCode() ?: WireCodec.ModStatus.INTERNAL_ERROR.code
            finish { it.error(nvErrorCode(status), e.message ?: "notifications request failed", null) }
        }
        try {
            start(id) { status, value ->
                if (status != WireCodec.ModStatus.OK.code) {
                    finish { it.error(nvErrorCode(status), "notifications request failed (status=$status)", null) }
                    return@start
                }
                val payload = try {
                    value()
                } catch (e: RuntimeException) {
                    fail(e)
                    return@start
                }
                finish { it.success(payload) }
            }
        } catch (e: RuntimeException) {
            // A throwing host must neither leave the request tracked (a later teardown would reply
            // again) nor escape to `onMethodCall`, which would reply a second time.
            fail(e)
        }
    }

    private fun failPending(
        status: WireCodec.ModStatus,
        message: String,
        cancelOn: AndroidNotificationsHost?,
        matches: (PendingReply) -> Boolean,
    ) {
        val drained = synchronized(pending) {
            pending.filterValues(matches).also { pending.keys.removeAll(it.keys) }
        }
        for ((id, reply) in drained) {
            cancelOn?.cancel(0L, id)
            if (reply.replied.compareAndSet(false, true)) {
                onMain { reply.result.error(nvErrorCode(status.code), message, null) }
            }
        }
    }

    companion object {
        const val CHANNEL_NAME = "io.github.nativeview.notifications/host"
    }
}
