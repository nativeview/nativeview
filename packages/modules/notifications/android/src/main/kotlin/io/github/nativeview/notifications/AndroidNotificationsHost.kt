package io.github.nativeview.notifications

import android.app.Activity
import android.content.Context
import android.os.Handler
import android.os.Looper
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ForegroundPresentation
import io.github.nativeview.hybrid.HybridNotificationsHost
import io.github.nativeview.hybrid.NotificationAction
import io.github.nativeview.hybrid.NotificationChannelSpec
import io.github.nativeview.hybrid.NotificationEventKind
import io.github.nativeview.hybrid.NotificationEventRecord
import io.github.nativeview.hybrid.NotificationPermission
import io.github.nativeview.hybrid.NotificationRequest
import io.github.nativeview.hybrid.NotificationsCapabilities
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
 * Native Android Direct-FFI notifications leaf implementing [HybridNotificationsHost] on top of
 * [NativeNotificationsHost] (`NotificationManager`, `NotificationChannel`, `POST_NOTIFICATIONS`,
 * and [NotificationActionReceiver]).
 *
 * Attach the active [Activity] via [attachActivity] and forward
 * `Activity.onRequestPermissionsResult` to [onRequestPermissionsResult] so runtime
 * `POST_NOTIFICATIONS` prompts complete on Android 13+ (API 33+).
 */
class AndroidNotificationsHost(
    val nativeHost: NativeNotificationsHost,
    activity: Activity? = null,
    mainExecutor: Executor? = null,
) : HybridNotificationsHost {

    constructor(
        context: Context,
        smallIconResId: Int = 0,
        activity: Activity? = null,
        mainExecutor: Executor? = null,
    ) : this(
        nativeHost = if (smallIconResId != 0) {
            NativeNotificationsHost(context, smallIconResId)
        } else {
            NativeNotificationsHost(context)
        },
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
    private val cancelled = LinkedHashSet<Long>()
    private val nextReqCode = AtomicInteger(REQUEST_CODE_BASE)

    @Volatile
    private var disposed = false

    @Volatile
    private var activityRef: WeakReference<Activity>? = activity?.let(::WeakReference)

    /** Attaches or detaches the [Activity] used for API 33+ `POST_NOTIFICATIONS` prompts. */
    fun attachActivity(activity: Activity?) {
        activityRef = activity?.let(::WeakReference)
    }

    /** Forwards [Activity.onRequestPermissionsResult] to complete pending permission requests. */
    fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        nativeHost.onRequestPermissionsResult(requestCode, permissions, grantResults)
    }

    /** Registers or clears the push event listener on the underlying [NativeNotificationsHost]. */
    fun setListener(listener: NativeNotificationsHost.EventListener?) {
        nativeHost.setListener(listener)
    }

    /** Detaches listeners, suppresses pending permission callbacks, and disposes [nativeHost]. */
    fun dispose() {
        disposed = true
        val pendingCodes: List<Int>
        synchronized(lock) {
            pendingCodes = ArrayList(inFlight.values)
            inFlight.clear()
            cancelled.clear()
        }
        for (code in pendingCodes) {
            nativeHost.cancelPermissionRequest(code)
        }
        nativeHost.dispose()
    }

    override fun capabilities(surfaceToken: Long): NotificationsCapabilities =
        NotificationsCapabilities(
            supportsActionButtons = true,
            maxActions = NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS,
            pushTransport = PushTransportKind.None,
        )

    override fun checkPermission(surfaceToken: Long): NotificationPermission {
        val raw = nativeHost.checkPermission(activityRef?.get())
        return NotificationPermission.fromRaw(raw)
    }

    override fun requestPermission(
        surfaceToken: Long,
        requestId: Long,
        onDone: (Int, NotificationPermission?) -> Unit,
    ) {
        if (disposed) {
            onDone(WireCodec.ModStatus.CANCELLED.code, null)
            return
        }
        val reqCode = allocateRequestCode()
        var supersededCode: Int? = null
        val alreadyCancelled = synchronized(lock) {
            if (disposed || cancelled.remove(requestId)) {
                true
            } else {
                supersededCode = inFlight.put(requestId, reqCode)
                false
            }
        }
        if (supersededCode != null) {
            nativeHost.cancelPermissionRequest(supersededCode!!)
        }
        if (alreadyCancelled) return

        uiExecutor.execute {
            val stillPending = synchronized(lock) { !disposed && inFlight[requestId] == reqCode }
            if (!stillPending) return@execute

            val completed = AtomicBoolean(false)
            val callLock = Any()
            var inCall = true
            var syncPerm: Int? = null

            val cb = NativeNotificationsHost.PermissionCallback { perm ->
                val deferToReturn = synchronized(callLock) {
                    if (inCall) {
                        syncPerm = perm
                        true
                    } else {
                        false
                    }
                }
                if (deferToReturn) return@PermissionCallback
                val active = synchronized(lock) { !disposed && inFlight.remove(requestId) == reqCode }
                if (!active || !completed.compareAndSet(false, true)) return@PermissionCallback
                onDone(WireCodec.ModStatus.OK.code, NotificationPermission.fromRaw(perm))
            }

            val status = try {
                nativeHost.requestPermission(activityRef?.get(), reqCode, cb)
            } catch (e: WireCodec.DirectException) {
                synchronized(callLock) { inCall = false }
                val active = synchronized(lock) { !disposed && inFlight.remove(requestId) == reqCode }
                if (active && completed.compareAndSet(false, true)) {
                    onDone(e.statusCode(), null)
                }
                return@execute
            } catch (_: Throwable) {
                synchronized(callLock) { inCall = false }
                val active = synchronized(lock) { !disposed && inFlight.remove(requestId) == reqCode }
                if (active && completed.compareAndSet(false, true)) {
                    onDone(WireCodec.ModStatus.INTERNAL_ERROR.code, null)
                }
                return@execute
            }

            val immediatePerm = synchronized(callLock) {
                inCall = false
                syncPerm
            }
            if (status != NativeNotificationsHost.STATUS_OK) {
                val active = synchronized(lock) { !disposed && inFlight.remove(requestId) == reqCode }
                if (active && completed.compareAndSet(false, true)) {
                    onDone(status, null)
                }
                return@execute
            }
            if (immediatePerm != null) {
                val active = synchronized(lock) { !disposed && inFlight.remove(requestId) == reqCode }
                if (active && completed.compareAndSet(false, true)) {
                    onDone(WireCodec.ModStatus.OK.code, NotificationPermission.fromRaw(immediatePerm))
                }
            }
        }
    }

    override fun scheduleOrShow(surfaceToken: Long, request: NotificationRequest) {
        val clean = NotificationValidator.validateAndSanitize(
            request.id,
            request.title,
            request.body,
            request.subtitle,
            request.tag,
            request.actions.map(NotificationAction::toValidatorAction),
        ) ?: throw WireCodec.DirectException(
            WireCodec.ModStatus.INVALID_ARG.code,
            "invalid notification request",
        )
        val status = nativeHost.scheduleOrShow(
            clean.id,
            clean.title,
            clean.body,
            clean.subtitle,
            clean.tag,
            request.urgency.rawValue,
            request.silent,
            clean.actions,
        )
        requireOk(status, "scheduleOrShow failed")
    }

    override fun cancelNotification(surfaceToken: Long, id: String) {
        if (!NotificationValidator.isValidId(id)) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "invalid notification id",
            )
        }
        requireOk(nativeHost.cancel(id), "cancelNotification failed")
    }

    override fun cancelAll(surfaceToken: Long) {
        requireOk(nativeHost.cancelAll(), "cancelAll failed")
    }

    override fun listPending(surfaceToken: Long): List<PendingNotificationInfo> =
        throw unsupported("listPending")

    override fun listDelivered(surfaceToken: Long): List<String> =
        throw unsupported("listDelivered")

    override fun upsertChannel(surfaceToken: Long, channel: NotificationChannelSpec) {
        throw unsupported("upsertChannel")
    }

    override fun deleteChannel(surfaceToken: Long, channelId: String) {
        throw unsupported("deleteChannel")
    }

    override fun setBadgeCount(surfaceToken: Long, count: Int?) {
        throw unsupported("setBadgeCount")
    }

    override fun setForegroundPresentation(surfaceToken: Long, policy: ForegroundPresentation) {
        throw unsupported("setForegroundPresentation")
    }

    override fun registerPush(
        surfaceToken: Long,
        requestId: Long,
        config: PushRegisterConfig,
        onDone: (Int, PushRegistration?) -> Unit,
    ) {
        onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
    }

    override fun unregisterPush(surfaceToken: Long, requestId: Long, onDone: (Int) -> Unit) {
        onDone(WireCodec.ModStatus.UNSUPPORTED.code)
    }

    override fun currentPushRegistration(surfaceToken: Long): PushRegistration? = null

    override fun pollEvents(surfaceToken: Long): List<NotificationEventRecord> {
        val raw = nativeHost.pollEvents()
        if (raw.isEmpty()) return emptyList()
        return raw.map(NativeNotificationsHost.EventRecord::toHybridRecord)
    }

    override fun pollPushMessages(surfaceToken: Long): List<PushMessageRecord> = emptyList()

    override fun cancel(surfaceToken: Long, requestId: Long) {
        val cancelledCode: Int? = synchronized(lock) {
            val active = inFlight.remove(requestId)
            if (active != null) {
                active
            } else {
                if (cancelled.size >= MAX_CANCEL_TOMBSTONES) {
                    val first = cancelled.iterator().next()
                    cancelled.remove(first)
                }
                cancelled.add(requestId)
                null
            }
        }
        if (cancelledCode != null) {
            nativeHost.cancelPermissionRequest(cancelledCode)
        }
    }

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

        private fun unsupported(method: String) =
            WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "$method is not supported on Android yet")

        private fun requireOk(status: Int, message: String) {
            if (status != NativeNotificationsHost.STATUS_OK) {
                throw WireCodec.DirectException(status, "$message (status=$status)")
            }
        }
    }
}

/** Maps a generated [NotificationAction] onto the shared Java [NotificationValidator.Action]. */
fun NotificationAction.toValidatorAction(): NotificationValidator.Action =
    NotificationValidator.Action(
        id,
        label,
        kind.rawValue,
        destructive,
        foreground,
        inputPlaceholder,
        submitLabel,
    )

/** Maps a polled/pushed Java [NativeNotificationsHost.EventRecord] onto [NotificationEventRecord]. */
fun NativeNotificationsHost.EventRecord.toHybridRecord(): NotificationEventRecord =
    NotificationEventRecord(
        kind = NotificationEventKind.fromRaw(kind),
        id = id,
        actionId = actionId,
        actionIndex = actionIndex,
    )
