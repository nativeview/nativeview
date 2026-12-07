package io.github.nativeview.notifications

import android.app.Activity
import android.content.Context
import android.os.Handler
import android.os.Looper
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.HybridNotificationsHost
import io.github.nativeview.hybrid.NotificationEventKind
import io.github.nativeview.hybrid.NotificationEventRecord
import io.github.nativeview.hybrid.NotificationPermission
import io.github.nativeview.hybrid.NotificationRequest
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
        synchronized(lock) {
            inFlight.clear()
            cancelled.clear()
        }
        nativeHost.dispose()
    }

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
        val alreadyCancelled = synchronized(lock) {
            if (cancelled.remove(requestId)) {
                true
            } else {
                inFlight[requestId] = reqCode
                false
            }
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
                synchronized(lock) { inFlight.remove(requestId) }
                if (completed.compareAndSet(false, true)) {
                    onDone(e.statusCode(), null)
                }
                return@execute
            } catch (_: Throwable) {
                synchronized(callLock) { inCall = false }
                synchronized(lock) { inFlight.remove(requestId) }
                if (completed.compareAndSet(false, true)) {
                    onDone(WireCodec.ModStatus.INTERNAL_ERROR.code, null)
                }
                return@execute
            }

            val immediatePerm = synchronized(callLock) {
                inCall = false
                syncPerm
            }
            if (status != NativeNotificationsHost.STATUS_OK) {
                synchronized(lock) { inFlight.remove(requestId) }
                if (completed.compareAndSet(false, true)) {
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
        validateRequest(request)
        val status = nativeHost.scheduleOrShow(
            request.id,
            request.title,
            request.body,
            request.subtitle,
            request.tag,
            request.urgency.rawValue,
            request.silent,
            request.actionLabels,
        )
        requireOk(status, "scheduleOrShow failed")
    }

    override fun cancelNotification(surfaceToken: Long, id: String) {
        if (!isValidIdentifier(id)) {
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

    override fun pollEvents(surfaceToken: Long): List<NotificationEventRecord> {
        val raw = nativeHost.pollEvents()
        if (raw.isEmpty()) return emptyList()
        val out = ArrayList<NotificationEventRecord>(raw.size)
        for (rec in raw) {
            out.add(
                NotificationEventRecord(
                    kind = NotificationEventKind.fromRaw(rec.kind),
                    id = rec.id,
                    actionIndex = rec.actionIndex,
                ),
            )
        }
        return out
    }

    override fun cancel(surfaceToken: Long, requestId: Long) {
        synchronized(lock) {
            if (inFlight.remove(requestId) != null) {
                return
            }
            if (cancelled.size >= MAX_CANCEL_TOMBSTONES) {
                val first = cancelled.iterator().next()
                cancelled.remove(first)
            }
            cancelled.add(requestId)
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

        private fun requireOk(status: Int, message: String) {
            if (status != NativeNotificationsHost.STATUS_OK) {
                throw WireCodec.DirectException(status, "$message (status=$status)")
            }
        }

        private fun isValidIdentifier(value: String): Boolean {
            if (value.isEmpty()) return false
            val utf8 = value.toByteArray(Charsets.UTF_8)
            if (utf8.size > NvNotificationsPolicy.MAX_NOTIFICATION_ID_BYTES) return false
            for (ch in value) {
                if (ch.isISOControl() || ch.isWhitespace()) return false
            }
            return true
        }

        private fun validateRequest(request: NotificationRequest) {
            if (!isValidIdentifier(request.id)) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "invalid notification id",
                )
            }
            if (request.title.isBlank() || request.title.indexOf('\u0000') >= 0) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "notification title must be non-blank without NUL bytes",
                )
            }
            if (request.body.indexOf('\u0000') >= 0) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "notification body must not contain NUL bytes",
                )
            }
            if (request.subtitle != null && request.subtitle.indexOf('\u0000') >= 0) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "notification subtitle must not contain NUL bytes",
                )
            }
            if (request.tag != null && !isValidIdentifier(request.tag)) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "invalid notification tag",
                )
            }
            if (request.actionLabels.size > NvNotificationsPolicy.MAX_NOTIFICATION_ACTION_LABELS) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "notification actionLabels exceeded ${NvNotificationsPolicy.MAX_NOTIFICATION_ACTION_LABELS}",
                )
            }
            for (label in request.actionLabels) {
                if (label.isBlank() || label.indexOf('\u0000') >= 0) {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.INVALID_ARG.code,
                        "notification action label must be non-blank without NUL bytes",
                    )
                }
            }
        }
    }
}
