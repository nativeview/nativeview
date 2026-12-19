package io.github.nativeview.notifications

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Handler
import android.os.Looper
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.ForegroundPresentation
import io.github.nativeview.hybrid.NotificationsProvider
import io.github.nativeview.hybrid.LiveSurfaceKind
import io.github.nativeview.hybrid.NotificationChannelSpec
import io.github.nativeview.hybrid.NotificationEventKind
import io.github.nativeview.hybrid.NotificationEventRecord
import io.github.nativeview.hybrid.NotificationPermission
import io.github.nativeview.hybrid.NotificationRequest
import io.github.nativeview.hybrid.NotificationsCapabilities
import io.github.nativeview.hybrid.NotificationsHostBridge
import io.github.nativeview.hybrid.PendingNotificationInfo
import io.github.nativeview.hybrid.PushMessageRecord
import io.github.nativeview.hybrid.PushRegisterConfig
import io.github.nativeview.hybrid.PushRegistration
import io.github.nativeview.hybrid.PushTransportKind
import io.github.nativeview.notifications.generated.NvNotificationsPolicy
import java.lang.ref.WeakReference
import java.util.concurrent.Executor
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger

/**
 * Native Android Direct-FFI notifications leaf implementing [NotificationsProvider] on top of
 * [NativeNotificationsHost] (`NotificationManager`, `NotificationChannel`, `AlarmManager`,
 * `RemoteInput`, and a pluggable [PushTokenProvider]).
 *
 * Attach the active [Activity] via [attachActivity], forward `Activity.onRequestPermissionsResult`
 * to [onRequestPermissionsResult], and forward the launch Activity's `onCreate` / `onNewIntent`
 * intents to [handleLaunchIntent] so notification taps produce `clicked` events.
 */
class AndroidNotificationsHost(
    val nativeHost: NativeNotificationsHost,
    activity: Activity? = null,
    mainExecutor: Executor? = null,
) : NotificationsProvider {

    constructor(
        context: Context,
        smallIconResId: Int = 0,
        activity: Activity? = null,
        mainExecutor: Executor? = null,
    ) : this(
        nativeHost = NativeNotificationsHost(context, smallIconResId),
        activity = activity,
        mainExecutor = mainExecutor,
    )

    private val uiExecutor: Executor = mainExecutor ?: run {
        val looper = Looper.getMainLooper()
        val handler = Handler(looper)
        Executor { runnable ->
            if (Looper.myLooper() == looper) runnable.run() else handler.post(runnable)
        }
    }

    private val lock = Any()
    private val inFlight = HashMap<Long, Int>()
    private val pushInFlight = HashSet<Long>()
    private val cancelled = LinkedHashSet<Long>()
    private val nextReqCode = AtomicInteger(REQUEST_CODE_BASE)

    @Volatile
    private var disposed = false

    @Volatile
    private var activityRef: WeakReference<Activity>? = activity?.let(::WeakReference)

    @Volatile
    private var sink: EventSink? = null

    private data class EventSink(val fnPtr: Long, val ctxPtr: Long)

    /** Forwards every event to the attached Direct-FFI sink (registered while a sink is attached). */
    private val sinkListener = object : NotificationEvents.Listener {
        override fun onNotificationEvent(record: NotificationEvents.Record) {
            val s = sink ?: return
            if (record.kind == NativeNotificationsHost.EVENT_DISMISSED) {
                NotificationsHostBridge.emitDismissed(s.fnPtr, s.ctxPtr, 0L, record.id)
            } else {
                NotificationsHostBridge.emitClicked(s.fnPtr, s.ctxPtr, 0L, record.toHybridRecord())
            }
        }

        override fun onPushTokenChanged(transport: Int, token: String?) {
            val s = sink ?: return
            if (token == null) return
            NotificationsHostBridge.emitPushTokenChanged(s.fnPtr, s.ctxPtr, 0L, registration(transport, token))
        }

        override fun onPushReceived(message: NotificationEvents.PushMessage) {
            val s = sink ?: return
            NotificationsHostBridge.emitPushReceived(s.fnPtr, s.ctxPtr, 0L, message.toHybridRecord())
        }
    }

    /** Attaches or detaches the [Activity] used for API 33+ `POST_NOTIFICATIONS` prompts. */
    fun attachActivity(activity: Activity?) {
        activityRef = activity?.let(::WeakReference)
    }

    /** Routes `clicked` / `dismissed` / `pushTokenChanged` / `pushReceived` into a Direct-FFI event sink. */
    fun attachEventSink(fnPtr: Long, ctxPtr: Long = 0L) {
        synchronized(lock) {
            if (disposed || fnPtr == 0L) {
                detachEventSinkLocked()
                return
            }
            sink = EventSink(fnPtr, ctxPtr)
            NotificationEvents.addListener(sinkListener)
        }
    }

    fun detachEventSink() {
        synchronized(lock) { detachEventSinkLocked() }
    }

    private fun detachEventSinkLocked() {
        NotificationEvents.removeListener(sinkListener)
        sink = null
    }

    /**
     * Forwards [Activity.onRequestPermissionsResult] to complete pending permission requests;
     * `true` when [requestCode] belonged to one of this host's requests.
     */
    fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ): Boolean = nativeHost.onRequestPermissionsResult(requestCode, permissions, grantResults)

    /** Dispatches the `clicked` event of a notification launch intent once (see [NativeNotificationsHost.handleLaunchIntent]). */
    fun handleLaunchIntent(intent: Intent?): Boolean = nativeHost.handleLaunchIntent(intent)

    /** Registers or clears the Kotlin-side listener on the underlying [NativeNotificationsHost]. */
    fun setListener(listener: NotificationEvents.Listener?) {
        nativeHost.setListener(listener)
    }

    /** Detaches listeners and the event sink, suppresses pending callbacks, and disposes [nativeHost]. */
    fun dispose() {
        val pendingCodes: List<Int>
        synchronized(lock) {
            disposed = true
            detachEventSinkLocked()
            pendingCodes = ArrayList(inFlight.values)
            inFlight.clear()
            pushInFlight.clear()
            cancelled.clear()
        }
        for (code in pendingCodes) {
            nativeHost.cancelPermissionRequest(code)
        }
        nativeHost.dispose()
    }

    override fun capabilities(surfaceToken: Long): NotificationsCapabilities {
        val transport = NativeNotificationsHost.pushTransportKind()
        return NotificationsCapabilities(
            supportsScheduling = true,
            supportsRepeatingSchedule = true,
            supportsActionButtons = true,
            supportsInlineReply = true,
            supportsChannels = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O,
            supportsAttachments = true,
            supportsAppBadge = true,
            supportsRemotePush = transport != 0,
            supportsSilentPush = transport != 0,
            supportsForegroundPolicy = true,
            maxActions = NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS,
            maxAttachments = 1,
            pushTransport = PushTransportKind.fromRaw(transport),
            liveSurface = LiveSurfaceKind.AndroidLiveUpdate,
            supportsLivePromoted = nativeHost.canPostPromotedNotifications(),
            supportsLiveProgress = true,
            supportsLiveTimer = true,
        )
    }

    override fun checkPermission(surfaceToken: Long): NotificationPermission =
        NotificationPermission.fromRaw(nativeHost.checkPermission(activityRef?.get()))

    override fun requestPermission(
        surfaceToken: Long,
        requestId: Long,
        onDone: (Int, NotificationPermission?) -> Unit,
    ) {
        val reqCode = allocateRequestCode()
        var supersededCode: Int? = null
        val start = synchronized(lock) {
            when {
                disposed -> AsyncStart.Disposed
                cancelled.remove(requestId) -> AsyncStart.Cancelled
                else -> {
                    supersededCode = inFlight.put(requestId, reqCode)
                    AsyncStart.Started
                }
            }
        }
        supersededCode?.let(nativeHost::cancelPermissionRequest)
        if (start == AsyncStart.Disposed) onDone(WireCodec.ModStatus.CANCELLED.code, null)
        if (start != AsyncStart.Started) return

        uiExecutor.execute {
            val stillPending = synchronized(lock) { !disposed && inFlight[requestId] == reqCode }
            if (!stillPending) return@execute

            val completed = AtomicBoolean(false)
            val callLock = Any()
            var inCall = true
            var syncPerm: Int? = null

            fun finish(status: Int, perm: NotificationPermission?) {
                // remove(key, value): a superseding request's entry is never taken by this one.
                val active = synchronized(lock) { !disposed && inFlight.remove(requestId, reqCode) }
                if (active && completed.compareAndSet(false, true)) onDone(status, perm)
            }

            val cb = NativeNotificationsHost.PermissionCallback { perm ->
                val deferToReturn = synchronized(callLock) {
                    if (inCall) syncPerm = perm
                    inCall
                }
                if (!deferToReturn) finish(WireCodec.ModStatus.OK.code, NotificationPermission.fromRaw(perm))
            }

            val status = try {
                nativeHost.requestPermission(activityRef?.get(), reqCode, cb)
            } catch (e: DirectException) {
                synchronized(callLock) { inCall = false }
                finish(e.statusCode(), null)
                return@execute
            } catch (_: Throwable) {
                synchronized(callLock) { inCall = false }
                finish(WireCodec.ModStatus.INTERNAL_ERROR.code, null)
                return@execute
            }

            val immediatePerm = synchronized(callLock) {
                inCall = false
                syncPerm
            }
            if (status != NativeNotificationsHost.STATUS_OK) {
                finish(status, null)
            } else if (immediatePerm != null) {
                finish(WireCodec.ModStatus.OK.code, NotificationPermission.fromRaw(immediatePerm))
            }
        }
    }

    override fun scheduleOrShow(surfaceToken: Long, request: NotificationRequest) {
        requireOk(nativeHost.scheduleOrShow(request.toContent()), "scheduleOrShow failed")
    }

    override fun cancelNotification(surfaceToken: Long, id: String) {
        requireOk(nativeHost.cancel(id), "cancelNotification failed")
    }

    override fun cancelAll(surfaceToken: Long) {
        requireOk(nativeHost.cancelAll(), "cancelAll failed")
    }

    override fun cancelAllPackage(surfaceToken: Long) {
        requireOk(nativeHost.cancelAllPackage(), "cancelAllPackage failed")
    }

    override fun listPending(surfaceToken: Long): List<PendingNotificationInfo> =
        nativeHost.listPending().map { p ->
            PendingNotificationInfo(
                id = p.id,
                title = p.title,
                channelId = p.channelId,
                nextFireUnixMs = p.nextFireUnixMs,
                repeats = p.repeats,
            )
        }

    override fun listDelivered(surfaceToken: Long): List<String> = nativeHost.listDelivered()

    override fun upsertChannel(surfaceToken: Long, channel: NotificationChannelSpec) {
        requireOk(nativeHost.upsertChannel(channel.toSpec()), "upsertChannel failed")
    }

    override fun deleteChannel(surfaceToken: Long, channelId: String) {
        requireOk(nativeHost.deleteChannel(channelId), "deleteChannel failed")
    }

    override fun setBadgeCount(surfaceToken: Long, count: Int?) {
        requireOk(nativeHost.setBadgeCount(count), "setBadgeCount failed")
    }

    override fun setForegroundPresentation(surfaceToken: Long, policy: ForegroundPresentation) {
        nativeHost.setForegroundPresentation(policy.showBanner, policy.playSound, policy.updateBadge, policy.addToList)
    }

    override fun registerPush(
        surfaceToken: Long,
        requestId: Long,
        config: PushRegisterConfig,
        onDone: (Int, PushRegistration?) -> Unit,
    ) {
        if (!NotificationValidator.isValidPushRegisterConfig(config.vapidPublicKey, config.serviceWorkerPath)) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
            return
        }
        if (!beginPush(requestId) { onDone(it, null) }) return
        nativeHost.registerPush { status, transport, token ->
            if (!endPush(requestId)) return@registerPush
            if (status == NativeNotificationsHost.STATUS_OK && token != null) {
                onDone(status, registration(transport, token))
            } else {
                onDone(if (status < 0) status else WireCodec.ModStatus.INTERNAL_ERROR.code, null)
            }
        }
    }

    override fun unregisterPush(surfaceToken: Long, requestId: Long, onDone: (Int) -> Unit) {
        if (!beginPush(requestId, onDone)) return
        nativeHost.unregisterPush { status, _, _ ->
            if (endPush(requestId)) onDone(status)
        }
    }

    override fun currentPushRegistration(surfaceToken: Long): PushRegistration? =
        nativeHost.currentPushRegistration()?.let { registration(it.transport, it.token) }

    override fun pollEvents(surfaceToken: Long): List<NotificationEventRecord> =
        nativeHost.pollEvents().map(NotificationEvents.Record::toHybridRecord)

    override fun pollPushMessages(surfaceToken: Long): List<PushMessageRecord> =
        nativeHost.pollPushMessages().map(NotificationEvents.PushMessage::toHybridRecord)

    override fun cancel(surfaceToken: Long, requestId: Long) {
        val cancelledCode: Int? = synchronized(lock) {
            val active = inFlight.remove(requestId)
            when {
                active != null -> active
                pushInFlight.remove(requestId) -> null
                else -> {
                    if (cancelled.size >= MAX_CANCEL_TOMBSTONES) cancelled.remove(cancelled.first())
                    cancelled.add(requestId)
                    null
                }
            }
        }
        cancelledCode?.let(nativeHost::cancelPermissionRequest)
    }

    /**
     * Starts tracking an async push request. `false` when it was cancelled before arrival (silently)
     * or the host is disposed (completing with `CANCELLED`).
     */
    private fun beginPush(requestId: Long, onDone: (Int) -> Unit): Boolean {
        val outcome = synchronized(lock) {
            when {
                disposed -> AsyncStart.Disposed
                cancelled.remove(requestId) -> AsyncStart.Cancelled
                else -> {
                    pushInFlight.add(requestId)
                    AsyncStart.Started
                }
            }
        }
        if (outcome == AsyncStart.Disposed) onDone(WireCodec.ModStatus.CANCELLED.code)
        return outcome == AsyncStart.Started
    }

    /** Outcome of registering an async request with this host. */
    private enum class AsyncStart { Started, Cancelled, Disposed }

    /** `true` exactly once for a live (not cancelled / disposed) push request. */
    private fun endPush(requestId: Long): Boolean = synchronized(lock) { !disposed && pushInFlight.remove(requestId) }

    private fun allocateRequestCode(): Int {
        while (true) {
            val cur = nextReqCode.get()
            val next = if (cur >= REQUEST_CODE_MAX) REQUEST_CODE_BASE else cur + 1
            if (nextReqCode.compareAndSet(cur, next)) return cur
        }
    }

    companion object {
        private const val REQUEST_CODE_BASE = 0x4E00
        private const val REQUEST_CODE_MAX = 0x7EFF
        private const val MAX_CANCEL_TOMBSTONES = 256

        private fun registration(transport: Int, token: String) =
            PushRegistration(transport = PushTransportKind.fromRaw(transport), token = token)

        private fun requireOk(status: Int, message: String) {
            if (status != NativeNotificationsHost.STATUS_OK) {
                throw DirectException(status, "$message (status=$status)")
            }
        }
    }
}
