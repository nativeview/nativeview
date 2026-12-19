package io.github.nativeview.webauth

import android.app.Activity
import android.content.Context
import android.net.Uri
import android.os.Handler
import android.os.Looper
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.WebAuthProvider
import io.github.nativeview.hybrid.WebAuthHostBridge
import io.github.nativeview.hybrid.WebAuthOutcome
import io.github.nativeview.hybrid.WebAuthRequest
import io.github.nativeview.hybrid.WebAuthResult
import java.lang.ref.WeakReference
import java.util.concurrent.Executor
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Native Android Direct-FFI web-auth leaf implementing [WebAuthProvider] on top of
 * [NativeWebAuthHost] (pure Android SDK Custom Tabs, zero AndroidX).
 */
class AndroidWebAuthHost(
    val nativeHost: NativeWebAuthHost,
    activity: Activity? = null,
    mainExecutor: Executor? = null,
) : WebAuthProvider {

    constructor(
        context: Context,
        activity: Activity? = null,
        mainExecutor: Executor? = null,
    ) : this(
        nativeHost = NativeWebAuthHost(context),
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
    private var activeRequestId: Long? = null
    private val cancelled = LinkedHashSet<Long>()

    @Volatile
    private var disposed = false

    @Volatile
    private var activityRef: WeakReference<Activity>? = activity?.let(::WeakReference)

    /** Attaches or detaches the [Activity] used to launch Custom Tabs in-task. */
    fun attachActivity(activity: Activity?) {
        activityRef = activity?.let(::WeakReference)
    }

    /** Delivers an incoming callback URI from `Activity.onNewIntent` / `onCreate`. */
    fun deliverCallbackUri(uri: Uri?): Boolean = nativeHost.deliverCallbackUri(uri)

    /** Forwards `Activity.onPause` to gate Custom Tabs cancellation on subsequent resume. */
    fun onHostPause() {
        nativeHost.onHostPause()
    }

    /** Forwards `Activity.onResume` so returning without callback resolves `Cancelled`. */
    fun onHostResume() {
        nativeHost.onHostResume()
    }

    /** Disposes the host and cancels any in-flight session. */
    fun dispose() {
        synchronized(lock) {
            disposed = true
            activeRequestId = null
            cancelled.clear()
        }
        nativeHost.dispose()
    }

    override fun canAuthenticate(surfaceToken: Long): Boolean = nativeHost.canAuthenticate()

    override fun authenticate(
        surfaceToken: Long,
        requestId: Long,
        request: WebAuthRequest,
        onDone: (Int, WebAuthResult?) -> Unit,
    ) {
        if (disposed) {
            onDone(WireCodec.ModStatus.CANCELLED.code, null)
            return
        }
        if (!WebAuthValidator.isValidAuthUrl(request.url) ||
            !WebAuthValidator.isValidCallbackScheme(request.callbackScheme)
        ) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
            return
        }

        val stateResult: Int = synchronized(lock) {
            if (disposed) {
                NativeWebAuthHost.STATUS_CANCELLED
            } else if (cancelled.remove(requestId)) {
                SUPPRESSED
            } else if (activeRequestId != null) {
                NativeWebAuthHost.STATUS_INVALID_ARG
            } else {
                activeRequestId = requestId
                NativeWebAuthHost.STATUS_OK
            }
        }
        if (stateResult == SUPPRESSED) return
        if (stateResult != NativeWebAuthHost.STATUS_OK) {
            onDone(stateResult, null)
            return
        }

        uiExecutor.execute {
            val stillActive = synchronized(lock) { !disposed && activeRequestId == requestId }
            if (!stillActive) return@execute

            val completed = AtomicBoolean(false)
            val status = nativeHost.authenticate(
                activityRef?.get(),
                request.url,
                request.callbackScheme,
                request.ephemeralSession,
            ) { resStatus, outcomeRaw, callbackUrl ->
                val wasActive = synchronized(lock) {
                    if (activeRequestId == requestId) {
                        activeRequestId = null
                        !disposed
                    } else {
                        false
                    }
                }
                if (!wasActive || !completed.compareAndSet(false, true)) return@authenticate
                if (resStatus == NativeWebAuthHost.STATUS_OK) {
                    val outcome = WebAuthOutcome.fromRaw(outcomeRaw)
                    onDone(
                        WireCodec.ModStatus.OK.code,
                        WebAuthResult(
                            outcome = outcome,
                            callbackUrl = if (outcome == WebAuthOutcome.Completed) callbackUrl else null,
                        ),
                    )
                } else {
                    onDone(resStatus, null)
                }
            }
            if (status != NativeWebAuthHost.STATUS_OK) {
                val wasActive = synchronized(lock) {
                    if (activeRequestId == requestId) {
                        activeRequestId = null
                        !disposed
                    } else {
                        false
                    }
                }
                if (wasActive && completed.compareAndSet(false, true)) {
                    onDone(status, null)
                }
            }
        }
    }

    override fun cancelSession(surfaceToken: Long) {
        val rc = nativeHost.cancelSession()
        if (rc != NativeWebAuthHost.STATUS_OK) {
            throw DirectException(rc, "cancelSession failed (status=$rc)")
        }
    }

    override fun cancel(surfaceToken: Long, requestId: Long) {
        val cancelNative = synchronized(lock) {
            if (activeRequestId == requestId) {
                activeRequestId = null
                true
            } else {
                if (cancelled.size >= MAX_CANCEL_TOMBSTONES) {
                    val first = cancelled.iterator().next()
                    cancelled.remove(first)
                }
                cancelled.add(requestId)
                false
            }
        }
        if (cancelNative) {
            nativeHost.cancelSession()
        }
    }

    companion object {
        private const val SUPPRESSED = 1
        private const val MAX_CANCEL_TOMBSTONES = 256

        /**
         * Creates an [AndroidWebAuthHost] bound to [nativeHost] and [activity] and registers it
         * into the native Direct-FFI host ops table via [WebAuthHostBridge].
         */
        @JvmStatic
        fun registerForActivity(nativeHost: NativeWebAuthHost, activity: Activity): AutoCloseable {
            val host = AndroidWebAuthHost(nativeHost, activity = activity)
            val reg = WebAuthHostBridge.register(
                NativeRuntime.registerHostOpsPtr(),
                host,
                NativeRuntime.unregisterHostOpsPtr(),
                NativeRuntime.registerWireBridgePtr(),
            )
            return AutoCloseable {
                try {
                    reg.close()
                } finally {
                    host.dispose()
                }
            }
        }
    }
}
