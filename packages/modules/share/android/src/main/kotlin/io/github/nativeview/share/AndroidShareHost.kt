package io.github.nativeview.share

import android.app.Activity
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ShareProvider
import io.github.nativeview.hybrid.ShareOutcome
import io.github.nativeview.hybrid.SharePayload
import io.github.nativeview.hybrid.ShareResult
import java.lang.ref.WeakReference
import java.util.concurrent.Executor

/**
 * Native Android Direct-FFI Share leaf implementing [ShareProvider] on top of [NativeShareHost]
 * (`Intent.ACTION_SEND` / `Intent.ACTION_SEND_MULTIPLE` + `Intent.createChooser(..., intentSender)`,
 * zero AndroidX).
 *
 * Uses Android's `IntentSender` chooser callback (`Intent.EXTRA_CHOSEN_COMPONENT`) to report
 * [ShareOutcome.Completed] with the real chosen [ComponentName] when a user picks a target, while
 * chooser dismissal (`onActivityResult` with `RESULT_CANCELED` and no chosen component) reports
 * [ShareOutcome.Dismissed].
 */
class AndroidShareHost(
    val nativeHost: NativeShareHost,
    activity: Activity? = null,
    mainExecutor: Executor? = null,
) : ShareProvider, NativeShareHost.ActivityResultDelegate {

    constructor(
        context: Context,
        activity: Activity? = null,
        mainExecutor: Executor? = null,
    ) : this(
        nativeHost = NativeShareHost(context),
        activity = activity,
        mainExecutor = mainExecutor,
    )

    private data class PendingShare(
        val requestId: Long,
        val onDone: (Int, ShareResult?) -> Unit,
    )

    private val uiExecutor: Executor = mainExecutor ?: run {
        val looper = Looper.getMainLooper()
        val handler = Handler(looper)
        Executor { runnable ->
            if (Looper.myLooper() == looper) runnable.run() else handler.post(runnable)
        }
    }

    private val lock = Any()
    private val inFlightByCode = HashMap<Int, PendingShare>()
    private val codeByRequestId = HashMap<Long, Int>()
    private val recentlyChosenCodes = LinkedHashSet<Int>()
    private val cancelled = LinkedHashSet<Long>()

    private val chosenAction: String =
        "$ACTION_CHOSEN_PREFIX.${System.identityHashCode(this)}"
    private var receiverRegistered = false

    private val chosenTargetReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (intent == null || intent.action != chosenAction) return
            val reqCode = intent.getIntExtra(EXTRA_NV_REQUEST_CODE, 0)
            if (reqCode != 0) onChooserTargetSelected(reqCode, NativeShareHost.extractChosenComponent(intent))
        }
    }

    @Volatile
    private var disposed = false

    @Volatile
    private var activityRef: WeakReference<Activity>? =
        (activity ?: NativeShareHost.currentHostActivity())?.let(::WeakReference)

    init {
        receiverRegistered = nativeHost.registerReceiverCompat(chosenTargetReceiver, chosenAction)
        NativeShareHost.registerActiveDelegate(this)
    }

    /** Broadcast action used by this host's chooser target [IntentSender]. */
    internal fun chosenBroadcastAction(): String = chosenAction

    /** Attaches or detaches the [Activity] used to present the system share chooser. */
    fun attachActivity(activity: Activity?) {
        activityRef = activity?.let(::WeakReference)
    }

    override fun onHostActivityAttached(activity: Activity?) {
        attachActivity(activity)
    }

    override fun onHostActivityResult(requestCode: Int, resultCode: Int, data: Intent?): Boolean {
        return onActivityResult(requestCode, resultCode, data)
    }

    /**
     * Handles `Intent.EXTRA_CHOSEN_COMPONENT` delivered by Android's `ChooserActivity` when the
     * user picks a target app. Completes the pending share request with [ShareOutcome.Completed]
     * and the flattened [ComponentName].
     */
    internal fun onChooserTargetSelected(requestCode: Int, component: ComponentName?) {
        val pending = synchronized(lock) {
            if (disposed) return
            val item = inFlightByCode.remove(requestCode)
            if (item != null) {
                codeByRequestId.remove(item.requestId)
                if (recentlyChosenCodes.size >= MAX_RECENT_CHOSEN) {
                    val first = recentlyChosenCodes.iterator().next()
                    recentlyChosenCodes.remove(first)
                }
                recentlyChosenCodes.add(requestCode)
            }
            item
        } ?: return
        val activityType = component?.flattenToShortString()?.takeIf {
            it.isNotEmpty() && ShareValidator.isValidActivityType(it)
        } ?: "android.intent.action.SEND"
        pending.onDone(
            WireCodec.ModStatus.OK.code,
            ShareResult(outcome = ShareOutcome.Completed, activityType = activityType),
        )
    }

    /**
     * Forwards `Activity.onActivityResult` to complete an in-flight share sheet request launched
     * via `startActivityForResult`.
     */
    fun onActivityResult(requestCode: Int, resultCode: Int, @Suppress("UNUSED_PARAMETER") data: Intent?): Boolean {
        val alreadyChosen = synchronized(lock) { recentlyChosenCodes.remove(requestCode) }
        if (alreadyChosen) {
            return true
        }
        val pending = synchronized(lock) {
            val item = inFlightByCode.remove(requestCode)
            if (item != null) {
                codeByRequestId.remove(item.requestId)
            }
            item
        } ?: return false
        if (disposed) return true
        val outcome = if (resultCode == Activity.RESULT_OK) {
            ShareOutcome.Completed
        } else {
            ShareOutcome.Dismissed
        }
        val activityType = if (outcome == ShareOutcome.Completed) "android.intent.action.SEND" else null
        pending.onDone(WireCodec.ModStatus.OK.code, ShareResult(outcome = outcome, activityType = activityType))
        return true
    }

    /** Settles every pending callback with `CANCELLED`, unregisters receivers, and marks disposed. */
    fun dispose() {
        disposed = true
        val pendingToCancel: List<PendingShare> = synchronized(lock) {
            val snapshot = ArrayList(inFlightByCode.values)
            inFlightByCode.clear()
            codeByRequestId.clear()
            recentlyChosenCodes.clear()
            cancelled.clear()
            snapshot
        }
        NativeShareHost.unregisterActiveDelegate(this)
        if (receiverRegistered) {
            receiverRegistered = false
            nativeHost.unregisterReceiverQuietly(chosenTargetReceiver)
        }
        for (pending in pendingToCancel) {
            try {
                pending.onDone(WireCodec.ModStatus.CANCELLED.code, null)
            } catch (_: Throwable) {
            }
        }
    }

    override fun canShare(surfaceToken: Long): Boolean = nativeHost.canShare()

    override fun share(
        surfaceToken: Long,
        requestId: Long,
        payload: SharePayload,
        onDone: (Int, ShareResult?) -> Unit,
    ) {
        if (disposed) {
            onDone(WireCodec.ModStatus.CANCELLED.code, null)
            return
        }
        val staged = try {
            payload.attachment?.let { file ->
                nativeHost.stageAttachment(payload.title, payload.text, payload.url, payload.filePaths, payload.subject, file.name,
                    file.mimeType, java.nio.ByteBuffer.wrap(file.data))
            }
        } catch (_: android.content.ActivityNotFoundException) {
            onDone(NativeShareHost.STATUS_UNSUPPORTED, null)
            return
        } catch (_: IllegalArgumentException) {
            onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
            return
        } catch (_: java.io.IOException) {
            onDone(NativeShareHost.STATUS_IO_ERROR, null)
            return
        }
        val files = if (staged == null) payload.filePaths else payload.filePaths + staged
        if (!ShareValidator.isValidPayload(
                payload.title,
                payload.text,
                payload.url,
                files,
                payload.subject,
            )
        ) {
            nativeHost.discardAttachment(staged)
            onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
            return
        }

        val reqCode = NativeShareHost.allocateRequestCode()
        var superseded: PendingShare? = null
        val alreadyCancelled = synchronized(lock) {
            if (disposed || cancelled.remove(requestId)) {
                true
            } else {
                val prevCode = codeByRequestId.put(requestId, reqCode)
                if (prevCode != null) {
                    superseded = inFlightByCode.remove(prevCode)
                }
                inFlightByCode[reqCode] = PendingShare(requestId, onDone)
                false
            }
        }
        superseded?.onDone?.invoke(WireCodec.ModStatus.CANCELLED.code, null)
        if (alreadyCancelled) {
            nativeHost.discardAttachment(staged)
            return
        }

        uiExecutor.execute {
            val active = synchronized(lock) {
                !disposed && codeByRequestId[requestId] == reqCode
            }
            if (!active) {
                nativeHost.discardAttachment(staged)
                return@execute
            }

            val activity = activityRef?.get() ?: NativeShareHost.currentHostActivity()
            val useResultCode = activity != null && !activity.isFinishing && !activity.isDestroyed
            val chosenSender = nativeHost.createChosenIntentSender(chosenAction, EXTRA_NV_REQUEST_CODE, reqCode)
            val status = nativeHost.launchShare(
                activity,
                if (useResultCode) reqCode else 0,
                payload.title,
                payload.text,
                payload.url,
                files,
                payload.subject,
                chosenSender,
            )

            if (status != NativeShareHost.STATUS_OK) {
                nativeHost.discardAttachment(staged)
                val pending = synchronized(lock) {
                    if (codeByRequestId[requestId] == reqCode) {
                        codeByRequestId.remove(requestId)
                        inFlightByCode.remove(reqCode)
                    } else {
                        null
                    }
                }
                pending?.onDone?.invoke(status, null)
                return@execute
            }

            if (!useResultCode) {
                // Launched from Application context without an Activity result hook; complete cleanly.
                val pending = synchronized(lock) {
                    if (codeByRequestId[requestId] == reqCode) {
                        codeByRequestId.remove(requestId)
                        inFlightByCode.remove(reqCode)
                    } else {
                        null
                    }
                }
                pending?.onDone?.invoke(
                    WireCodec.ModStatus.OK.code,
                    ShareResult(
                        outcome = ShareOutcome.Completed,
                        activityType = "android.intent.action.SEND",
                    ),
                )
            }
        }
    }

    override fun cancel(surfaceToken: Long, requestId: Long) {
        synchronized(lock) {
            val code = codeByRequestId.remove(requestId)
            if (code != null) {
                inFlightByCode.remove(code)
            } else {
                if (cancelled.size >= MAX_CANCEL_TOMBSTONES) {
                    val first = cancelled.iterator().next()
                    cancelled.remove(first)
                }
                cancelled.add(requestId)
            }
        }
    }

    companion object {
        private const val MAX_CANCEL_TOMBSTONES = 256
        private const val MAX_RECENT_CHOSEN = 64
        private const val ACTION_CHOSEN_PREFIX = "io.github.nativeview.share.CHOSEN"
        internal const val EXTRA_NV_REQUEST_CODE = "io.github.nativeview.share.REQUEST_CODE"
    }
}
