package io.github.nativeview.appscene

import android.app.Activity
import android.app.Dialog
import android.app.PictureInPictureParams
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Insets
import android.hardware.display.DisplayManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.DisplayMetrics
import android.util.Rational
import android.view.Display
import android.view.Gravity
import android.view.ViewGroup
import android.view.WindowInsets
import android.widget.FrameLayout
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.AppPresence
import io.github.nativeview.hybrid.AppSceneCapabilities
import io.github.nativeview.hybrid.AppSceneHostBridge
import io.github.nativeview.hybrid.DismissPolicy
import io.github.nativeview.hybrid.DisplayInfo
import io.github.nativeview.hybrid.FlyoutReanchorSpec
import io.github.nativeview.hybrid.HybridAppSceneHost
import io.github.nativeview.hybrid.SceneState
import io.github.nativeview.hybrid.ScreenRect
import io.github.nativeview.hybrid.SurfaceLifecycleKind
import io.github.nativeview.hybrid.SurfaceOpenSpec
import io.github.nativeview.hybrid.SurfaceRole
import java.lang.ref.WeakReference
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import kotlin.math.roundToInt

/** Hook allowing hosts/tests to handle platform app-icon badge updates (notifications/shortcuts). */
fun interface AppBadgeDelegate {
    fun setBadge(context: Context, label: String?, count: Int)
}

/** Hook allowing hosts/tests to present/dismiss native Android modal bottom sheets. */
interface SheetPresenterDelegate {
    fun presentSheet(
        activity: Activity,
        surfaceId: Int,
        title: String,
        transientDismiss: Boolean,
        onDismiss: () -> Unit,
    )

    fun dismissSheet(surfaceId: Int)
}

/**
 * Native Android Direct-FFI `app-scene` leaf (`NV_MOD_APP_SCENE_SERVICE_ID = 0x001A`) backed by:
 * - Honest tablet/foldable/DeX/ChromeOS/multi-window detection for `supportsMultiSurface`.
 * - Honest API 26+ + `FEATURE_PICTURE_IN_PICTURE` check for `supportsPip`.
 * - `FLAG_ACTIVITY_LAUNCH_ADJACENT | FLAG_ACTIVITY_NEW_TASK | FLAG_ACTIVITY_MULTIPLE_TASK` for `Secondary`.
 * - `Activity.enterPictureInPictureMode` for `PictureInPicture`.
 * - Main-thread marshaled native bottom-sheet / Dialog presentation for `Sheet` / `AnchoredFlyout`.
 * - `DisplayManager.getDisplays()` + API 30+ window-insets work area for `listDisplays()`.
 * - Notification / launcher shortcut badge broadcast helper for `setAppBadge()`.
 */
class AndroidAppSceneHost(
    context: Context,
    activity: Activity? = context as? Activity,
    private val badgeHelper: AppBadgeDelegate? = null,
    private val sheetPresenter: SheetPresenterDelegate? = null,
    private val secondaryLauncher: ((Activity, Intent) -> Unit)? = null,
    private val pipLauncher: ((Activity, Float, Float) -> Boolean)? = null,
    private val lifecycleEmitter: ((Long, Int, SurfaceLifecycleKind) -> Int)? = null,
    private val stateEmitter: ((Long, Int, SceneState) -> Int)? = null,
    private val mainExecutor: Executor = defaultMainExecutor(),
) : HybridAppSceneHost, AutoCloseable {
    private val appContext: Context = context.applicationContext ?: context
    private val lock = Any()
    @Volatile private var activityRef: WeakReference<Activity>? = activity?.let { WeakReference(it) }
    @Volatile private var eventSinkFnPtr: Long = 0L

    private data class SurfaceRecord(
        val id: Int,
        val key: String,
        val singleton: Boolean,
        val role: SurfaceRole,
        var title: String,
        var bounds: ScreenRect,
        val dismiss: DismissPolicy = DismissPolicy.Manual,
        var state: SceneState = SceneState.Normal,
        var closePending: Boolean = false,
        val hibernateOnDismiss: Boolean = false,
    )

    private var nextSurfaceId: Int = 1
    private val surfaces = LinkedHashMap<Int, SurfaceRecord>()
    private val singletons = HashMap<String, Int>()
    private val dialogs = HashMap<Int, Dialog>()
    @Volatile var lastBadgeLabel: String? = null
        private set
    @Volatile var lastBadgeCount: Int = 0
        private set

    fun attachActivity(activity: Activity?) {
        val previous = activityRef?.get()
        if (previous !== activity) {
            dismissAllDialogs()
        }
        activityRef = activity?.let { WeakReference(it) }
    }

    fun attachEventSink(sinkFnPtr: Long) {
        eventSinkFnPtr = sinkFnPtr
    }

    fun detachEventSink() {
        eventSinkFnPtr = 0L
    }

    override fun close() {
        detachEventSink()
        dismissAllDialogs()
        activityRef = null
        synchronized(lock) {
            surfaces.clear()
            singletons.clear()
        }
    }

    internal fun activeDialogCount(): Int = synchronized(lock) { dialogs.size }

    override fun capabilities(surfaceToken: Long): AppSceneCapabilities {
        val multiSurface = detectSupportsMultiSurface()
        return AppSceneCapabilities(
            supportsMultiSurface = multiSurface,
            supportsAccessoryMode = false,
            supportsAnchoredFlyout = multiSurface,
            supportsStatusItemAnchor = false,
            supportsGlobalPositioning = false,
            supportsSheet = true,
            supportsPip = detectSupportsPip(),
            supportsBackdropMaterial = false,
            supportsAppBadge = true,
        )
    }

    override fun setAppPresence(surfaceToken: Long, presence: AppPresence) {
        if (presence != AppPresence.Standard) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.UNSUPPORTED.code,
                "Android does not support Accessory or Adaptive process presence",
            )
        }
    }

    override fun setAppBadge(surfaceToken: Long, label: String?) {
        AndroidAppSceneHelpers.validateBadge(label)
        val count = AndroidAppSceneHelpers.parseBadgeCount(label)
        lastBadgeLabel = label
        lastBadgeCount = count
        val helper = badgeHelper
        if (helper != null) {
            helper.setBadge(appContext, label, count)
            return
        }
        AndroidAppSceneHelpers.dispatchLauncherBadgeBroadcast(appContext, ACTION_UPDATE_BADGE, count)
    }

    override fun requestAppQuit(surfaceToken: Long) {
        val act = currentActivity()
            ?: throw WireCodec.DirectException(
                WireCodec.ModStatus.UNSUPPORTED.code,
                "no attached Activity to quit",
            )
        runOnMainAsync { act.finishAffinity() }
    }

    override fun openSurface(surfaceToken: Long, spec: SurfaceOpenSpec): Int {
        AndroidAppSceneHelpers.validateOpenSpec(spec)
        return openOrReuse(surfaceToken, spec)
    }

    override fun toggleSurface(surfaceToken: Long, spec: SurfaceOpenSpec): Int? {
        AndroidAppSceneHelpers.validateOpenSpec(spec)
        val existingVisible = synchronized(lock) {
            val id = singletons[spec.surfaceKey]
            val rec = id?.let { surfaces[it] }
            if (rec != null && rec.state != SceneState.Hibernated) rec else null
        }
        if (existingVisible != null) {
            closeSurface(surfaceToken, existingVisible.id, !existingVisible.hibernateOnDismiss)
            return null
        }
        return openOrReuse(surfaceToken, spec.copy(singleton = true))
    }

    override fun closeSurface(surfaceToken: Long, surfaceId: Int, force: Boolean) {
        if (surfaceId <= 0) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "surface_id must be non-zero")
        }
        val rec = requireSurface(surfaceId)
        if (!force && rec.hibernateOnDismiss) {
            val changed = synchronized(lock) {
                if (rec.state == SceneState.Hibernated) false else {
                    rec.state = SceneState.Hibernated
                    true
                }
            }
            if (changed) {
                dismissPlatformUi(surfaceId)
                emitState(surfaceToken, surfaceId, SceneState.Hibernated)
                emitLifecycle(surfaceToken, surfaceId, SurfaceLifecycleKind.Hibernated)
            }
            return
        }
        if (!force) {
            val emitReq = synchronized(lock) {
                if (rec.closePending) false else {
                    rec.closePending = true
                    true
                }
            }
            if (emitReq) {
                emitLifecycle(surfaceToken, surfaceId, SurfaceLifecycleKind.CloseRequested)
            }
            return
        }
        removeSurface(surfaceToken, surfaceId)
    }

    override fun focusSurface(surfaceToken: Long, surfaceId: Int) {
        requireSurface(surfaceId)
        emitLifecycle(surfaceToken, surfaceId, SurfaceLifecycleKind.Focused)
    }

    override fun setSurfaceTitle(surfaceToken: Long, surfaceId: Int, title: String) {
        AndroidAppSceneHelpers.validateTitle(title)
        val rec = requireSurface(surfaceId)
        synchronized(lock) { rec.title = title }
        if (rec.role == SurfaceRole.Primary) {
            val act = currentActivity()
            if (act != null) {
                runOnMainAsync { act.title = title }
            }
        }
    }

    override fun setSurfaceBounds(surfaceToken: Long, surfaceId: Int, bounds: ScreenRect) {
        AndroidAppSceneHelpers.validateRect(bounds, requirePositive = true, label = "bounds")
        val rec = requireSurface(surfaceId)
        synchronized(lock) { rec.bounds = bounds }
    }

    override fun setSurfaceState(surfaceToken: Long, surfaceId: Int, state: SceneState) {
        val snapshot = synchronized(lock) {
            val rec = surfaces[surfaceId]
                ?: throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "surface $surfaceId not found",
                )
            Triple(rec.copy(), rec.state == SceneState.Hibernated, rec.state != state)
        }
        val (recCopy, wasHibernated, changed) = snapshot
        if (wasHibernated && state != SceneState.Hibernated) {
            realizeRecord(surfaceToken, recCopy)
        }
        synchronized(lock) {
            surfaces[surfaceId]?.state = state
        }
        if (state == SceneState.Hibernated && !wasHibernated) {
            dismissPlatformUi(surfaceId)
        }
        if (changed) {
            emitState(surfaceToken, surfaceId, state)
            if (wasHibernated && state != SceneState.Hibernated) {
                emitLifecycle(surfaceToken, surfaceId, SurfaceLifecycleKind.Shown)
            } else if (state == SceneState.Hibernated) {
                emitLifecycle(surfaceToken, surfaceId, SurfaceLifecycleKind.Hibernated)
            }
        }
    }

    override fun reanchorFlyout(surfaceToken: Long, spec: FlyoutReanchorSpec) {
        if (spec.surfaceId <= 0) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "surface_id must be non-zero")
        }
        AndroidAppSceneHelpers.validateFlyoutAnchor(
            spec.anchorKind,
            spec.anchorId,
            parentSurfaceId = 0,
            anchorRect = spec.anchorRect,
            isReanchor = true,
        )
        val rec = requireSurface(spec.surfaceId)
        if (rec.role != SurfaceRole.AnchoredFlyout) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "surface ${spec.surfaceId} is not an AnchoredFlyout",
            )
        }
        val anchor = spec.anchorRect!!
        synchronized(lock) {
            rec.bounds = rec.bounds.copy(x = anchor.x, y = anchor.y)
        }
    }

    override fun respondCloseRequest(surfaceToken: Long, surfaceId: Int, allow: Boolean) {
        val rec = requireSurface(surfaceId)
        val pending = synchronized(lock) {
            if (!rec.closePending) false else {
                rec.closePending = false
                true
            }
        }
        if (!pending) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "surface $surfaceId is not close-pending",
            )
        }
        if (allow) {
            removeSurface(surfaceToken, surfaceId)
        }
    }

    override fun listDisplays(surfaceToken: Long): List<DisplayInfo> {
        val dm = appContext.getSystemService(Context.DISPLAY_SERVICE) as? DisplayManager
        val displays = dm?.displays.orEmpty()
        val actInsets = activeActivityInsets()
        if (displays.isEmpty()) {
            val metrics = appContext.resources.displayMetrics
            return listOf(AndroidAppSceneHelpers.displayInfoFromMetrics(1, metrics, isPrimary = true, insets = actInsets))
        }
        val primaryIdx = displays.indexOfFirst { it.displayId == Display.DEFAULT_DISPLAY }
            .let { if (it >= 0) it else 0 }
        return displays.mapIndexed { idx, display ->
            val metrics = DisplayMetrics()
            @Suppress("DEPRECATION")
            display.getRealMetrics(metrics)
            if (metrics.widthPixels <= 0 || metrics.heightPixels <= 0) {
                @Suppress("DEPRECATION")
                display.getMetrics(metrics)
            }
            val effectiveMetrics = if (metrics.widthPixels > 0 && metrics.heightPixels > 0) {
                metrics
            } else {
                appContext.resources.displayMetrics
            }
            val isPrimary = idx == primaryIdx
            val insets = if (isPrimary) actInsets else null
            AndroidAppSceneHelpers.displayInfoFromMetrics(display.displayId + 1, effectiveMetrics, isPrimary, insets)
        }
    }

    private fun activeActivityInsets(): Insets? {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return null
        return try {
            val act = currentActivity() ?: return null
            val wm = act.windowManager ?: return null
            val wi = wm.currentWindowMetrics.windowInsets
            wi.getInsetsIgnoringVisibility(
                WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout(),
            )
        } catch (_: Throwable) {
            null
        }
    }

    private fun openOrReuse(surfaceToken: Long, spec: SurfaceOpenSpec): Int {
        when (spec.role) {
            SurfaceRole.Secondary, SurfaceRole.FloatingPanel, SurfaceRole.AnchoredFlyout -> {
                if (!detectSupportsMultiSurface()) {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.UNSUPPORTED.code,
                        "device is not in multi-window/tablet/desktop mode",
                    )
                }
            }
            SurfaceRole.PictureInPicture -> {
                if (!detectSupportsPip()) {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.UNSUPPORTED.code,
                        "Picture-in-Picture is not supported on this device",
                    )
                }
            }
            SurfaceRole.Primary, SurfaceRole.Sheet -> {}
        }

        val reused = synchronized(lock) {
            if (spec.singleton) {
                val id = singletons[spec.surfaceKey]
                val rec = id?.let { surfaces[it] }
                if (rec != null) Pair(rec.copy(), rec.state == SceneState.Hibernated) else null
            } else {
                null
            }
        }
        if (reused != null) {
            val (recCopy, wasHibernated) = reused
            if (wasHibernated) {
                realizeRecord(surfaceToken, recCopy)
                synchronized(lock) { surfaces[recCopy.id]?.state = SceneState.Normal }
                emitState(surfaceToken, recCopy.id, SceneState.Normal)
                emitLifecycle(surfaceToken, recCopy.id, SurfaceLifecycleKind.Shown)
            }
            emitLifecycle(surfaceToken, recCopy.id, SurfaceLifecycleKind.Focused)
            return recCopy.id
        }

        val rec = synchronized(lock) {
            val id = allocSurfaceIdLocked()
            val created = SurfaceRecord(
                id = id,
                key = spec.surfaceKey,
                singleton = spec.singleton,
                role = spec.role,
                title = spec.title,
                bounds = spec.initialBounds,
                dismiss = spec.dismiss,
                hibernateOnDismiss = spec.hibernateOnDismiss,
            )
            surfaces[id] = created
            if (spec.singleton) singletons[spec.surfaceKey] = id
            created.copy()
        }

        try {
            realizeRecord(surfaceToken, rec)
        } catch (t: Throwable) {
            dismissPlatformUi(rec.id)
            synchronized(lock) {
                surfaces.remove(rec.id)
                if (spec.singleton && singletons[spec.surfaceKey] == rec.id) {
                    singletons.remove(spec.surfaceKey)
                }
            }
            throw t
        }
        emitLifecycle(surfaceToken, rec.id, SurfaceLifecycleKind.Opened)
        return rec.id
    }

    private fun allocSurfaceIdLocked(): Int {
        if (nextSurfaceId == Int.MAX_VALUE) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INTERNAL_ERROR.code, "surface_id space exhausted")
        }
        while (surfaces.containsKey(nextSurfaceId)) {
            if (nextSurfaceId == Int.MAX_VALUE) {
                throw WireCodec.DirectException(WireCodec.ModStatus.INTERNAL_ERROR.code, "surface_id space exhausted")
            }
            nextSurfaceId += 1
        }
        val id = nextSurfaceId
        nextSurfaceId += 1
        return id
    }

    private fun realizeRecord(surfaceToken: Long, rec: SurfaceRecord) {
        when (rec.role) {
            SurfaceRole.Primary -> {
                if (rec.title.isNotEmpty()) {
                    val act = currentActivity()
                    if (act != null) runOnMainAsync { act.title = rec.title }
                }
            }
            SurfaceRole.Secondary, SurfaceRole.FloatingPanel -> {
                val act = currentActivity()
                    ?: throw WireCodec.DirectException(
                        WireCodec.ModStatus.UNSUPPORTED.code,
                        "no attached Activity for Secondary surface launch",
                    )
                val intent = Intent(act, act.javaClass).apply {
                    addFlags(
                        Intent.FLAG_ACTIVITY_LAUNCH_ADJACENT or
                            Intent.FLAG_ACTIVITY_NEW_TASK or
                            Intent.FLAG_ACTIVITY_MULTIPLE_TASK,
                    )
                    putExtra(EXTRA_NV_SURFACE_ID, rec.id)
                    putExtra(EXTRA_NV_SURFACE_KEY, rec.key)
                    putExtra(EXTRA_NV_SURFACE_TITLE, rec.title)
                }
                val launcher = secondaryLauncher
                if (launcher != null) {
                    launcher(act, intent)
                } else {
                    runOnMainSync { act.startActivity(intent) }
                }
            }
            SurfaceRole.PictureInPicture -> {
                val act = currentActivity()
                    ?: throw WireCodec.DirectException(
                        WireCodec.ModStatus.UNSUPPORTED.code,
                        "no attached Activity for Picture-in-Picture",
                    )
                val custom = pipLauncher
                val entered = if (custom != null) {
                    custom(act, rec.bounds.width, rec.bounds.height)
                } else {
                    runOnMainSync { enterActivityPip(act, rec.bounds.width, rec.bounds.height) }
                }
                if (!entered) {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.UNSUPPORTED.code,
                        "Activity.enterPictureInPictureMode rejected or unsupported",
                    )
                }
            }
            SurfaceRole.Sheet, SurfaceRole.AnchoredFlyout -> {
                val act = currentActivity()
                    ?: throw WireCodec.DirectException(
                        WireCodec.ModStatus.UNSUPPORTED.code,
                        "no attached Activity to present modal sheet",
                    )
                val transientDismiss = rec.dismiss == DismissPolicy.Transient
                val presenter = sheetPresenter
                if (presenter != null) {
                    presenter.presentSheet(act, rec.id, rec.title, transientDismiss) {
                        handleNativeDismissed(surfaceToken, rec.id)
                    }
                } else {
                    runOnMainSync {
                        presentDefaultBottomSheetDialog(act, surfaceToken, rec.id, transientDismiss)
                    }
                }
            }
        }
    }

    private fun presentDefaultBottomSheetDialog(
        activity: Activity,
        surfaceToken: Long,
        surfaceId: Int,
        transientDismiss: Boolean,
    ) {
        val dialog = Dialog(activity)
        dialog.setCancelable(transientDismiss)
        dialog.setCanceledOnTouchOutside(transientDismiss)
        dialog.setContentView(FrameLayout(activity))
        dialog.window?.let { win ->
            win.setGravity(Gravity.BOTTOM)
            win.setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        }
        dialog.setOnDismissListener {
            val wasTracked = synchronized(lock) {
                if (dialogs[surfaceId] === dialog) {
                    dialogs.remove(surfaceId)
                    true
                } else {
                    false
                }
            }
            if (wasTracked) {
                handleNativeDismissed(surfaceToken, surfaceId)
            }
        }
        try {
            dialog.show()
            synchronized(lock) { dialogs[surfaceId] = dialog }
        } catch (t: Throwable) {
            try {
                dialog.dismiss()
            } catch (_: Throwable) {
            }
            throw t
        }
    }

    private fun handleNativeDismissed(surfaceToken: Long, surfaceId: Int) {
        val action = synchronized(lock) {
            val rec = surfaces[surfaceId] ?: return
            if (rec.hibernateOnDismiss) {
                if (rec.state == SceneState.Hibernated) 0 else {
                    rec.state = SceneState.Hibernated
                    1
                }
            } else {
                surfaces.remove(surfaceId)
                if (rec.singleton && singletons[rec.key] == surfaceId) {
                    singletons.remove(rec.key)
                }
                2
            }
        }
        when (action) {
            1 -> {
                emitLifecycle(surfaceToken, surfaceId, SurfaceLifecycleKind.DismissedOutside)
                emitState(surfaceToken, surfaceId, SceneState.Hibernated)
                emitLifecycle(surfaceToken, surfaceId, SurfaceLifecycleKind.Hibernated)
            }
            2 -> {
                emitLifecycle(surfaceToken, surfaceId, SurfaceLifecycleKind.DismissedOutside)
                emitLifecycle(surfaceToken, surfaceId, SurfaceLifecycleKind.Closed)
            }
        }
    }

    private fun dismissPlatformUi(surfaceId: Int) {
        sheetPresenter?.dismissSheet(surfaceId)
        val dlg = synchronized(lock) { dialogs.remove(surfaceId) } ?: return
        runOnMainAsync {
            if (dlg.isShowing) {
                try {
                    dlg.dismiss()
                } catch (_: Throwable) {
                }
            }
        }
    }

    private fun dismissAllDialogs() {
        val snapshot = synchronized(lock) {
            val list = ArrayList(dialogs.values)
            val ids = ArrayList(dialogs.keys)
            dialogs.clear()
            Pair(list, ids)
        }
        for (id in snapshot.second) {
            sheetPresenter?.dismissSheet(id)
        }
        if (snapshot.first.isNotEmpty()) {
            runOnMainAsync {
                for (dlg in snapshot.first) {
                    if (dlg.isShowing) {
                        try {
                            dlg.dismiss()
                        } catch (_: Throwable) {
                        }
                    }
                }
            }
        }
    }

    private fun removeSurface(surfaceToken: Long, surfaceId: Int) {
        val removed = synchronized(lock) {
            val rec = surfaces.remove(surfaceId)
            if (rec != null && rec.singleton && singletons[rec.key] == surfaceId) {
                singletons.remove(rec.key)
            }
            rec
        }
        dismissPlatformUi(surfaceId)
        if (removed != null) {
            emitLifecycle(surfaceToken, surfaceId, SurfaceLifecycleKind.Closed)
        }
    }

    private fun requireSurface(surfaceId: Int): SurfaceRecord {
        if (surfaceId <= 0) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "surface_id must be non-zero")
        }
        return synchronized(lock) {
            surfaces[surfaceId]
                ?: throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "surface $surfaceId not found",
                )
        }
    }

    private fun currentActivity(): Activity? = activityRef?.get()?.takeUnless { it.isFinishing }

    private fun isMainThread(): Boolean {
        val main = try {
            Looper.getMainLooper()
        } catch (_: Throwable) {
            null
        }
        return main == null || Looper.myLooper() == main
    }

    private fun runOnMainAsync(block: () -> Unit) {
        if (isMainThread()) {
            block()
        } else {
            mainExecutor.execute(block)
        }
    }

    private fun <T> runOnMainSync(block: () -> T): T {
        if (isMainThread()) {
            return block()
        }
        val result = AtomicReference<T>()
        val error = AtomicReference<Throwable>()
        val latch = CountDownLatch(1)
        mainExecutor.execute {
            try {
                result.set(block())
            } catch (t: Throwable) {
                error.set(t)
            } finally {
                latch.countDown()
            }
        }
        if (!latch.await(MAIN_THREAD_WAIT_MS, TimeUnit.MILLISECONDS)) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INTERNAL_ERROR.code,
                "timed out waiting for Android main thread",
            )
        }
        error.get()?.let { throw it }
        @Suppress("UNCHECKED_CAST")
        return result.get() as T
    }

    internal fun detectSupportsPip(): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return false
        return appContext.packageManager?.hasSystemFeature(FEATURE_PICTURE_IN_PICTURE) == true
    }

    internal fun detectSupportsMultiSurface(): Boolean {
        val act = currentActivity()
        if (act != null && act.isInMultiWindowMode) {
            return true
        }
        val config = (act ?: appContext).resources.configuration
        if (config.smallestScreenWidthDp >= LARGE_SCREEN_MIN_SW_DP) {
            return true
        }
        if ((config.uiMode and Configuration.UI_MODE_TYPE_MASK) == Configuration.UI_MODE_TYPE_DESK) {
            return true
        }
        val pm = appContext.packageManager ?: return false
        return pm.hasSystemFeature(FEATURE_PC) ||
            pm.hasSystemFeature("org.chromium.arc") ||
            pm.hasSystemFeature("org.chromium.arc.device_management")
    }

    internal fun enterActivityPip(activity: Activity, width: Float, height: Float): Boolean {
        return try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                val w = width.roundToInt().coerceAtLeast(1)
                val h = height.roundToInt().coerceAtLeast(1)
                val clampedRatio = AndroidAppSceneHelpers.clampPipAspectRatio(w, h)
                val params = PictureInPictureParams.Builder()
                    .setAspectRatio(clampedRatio)
                    .build()
                activity.enterPictureInPictureMode(params)
            } else {
                false
            }
        } catch (_: Throwable) {
            false
        }
    }

    private fun emitLifecycle(targetToken: Long, surfaceId: Int, kind: SurfaceLifecycleKind): Int {
        lifecycleEmitter?.let { return it(targetToken, surfaceId, kind) }
        val fn = eventSinkFnPtr
        if (fn == 0L) return WireCodec.ModStatus.OK.code
        return AppSceneHostBridge.emitSurfaceLifecycle(fn, 0L, targetToken, surfaceId, kind)
    }

    private fun emitState(targetToken: Long, surfaceId: Int, state: SceneState): Int {
        stateEmitter?.let { return it(targetToken, surfaceId, state) }
        val fn = eventSinkFnPtr
        if (fn == 0L) return WireCodec.ModStatus.OK.code
        return AppSceneHostBridge.emitSurfaceStateChanged(fn, 0L, targetToken, surfaceId, state)
    }

    companion object {
        const val EXTRA_NV_SURFACE_ID = "io.github.nativeview.app_scene.SURFACE_ID"
        const val EXTRA_NV_SURFACE_KEY = "io.github.nativeview.app_scene.SURFACE_KEY"
        const val EXTRA_NV_SURFACE_TITLE = "io.github.nativeview.app_scene.SURFACE_TITLE"
        const val ACTION_UPDATE_BADGE = "android.intent.action.BADGE_COUNT_UPDATE"
        const val LARGE_SCREEN_MIN_SW_DP = 600
        private const val FEATURE_PC = "android.hardware.type.pc"
        private const val FEATURE_PICTURE_IN_PICTURE = "android.software.picture_in_picture"
        private const val MAIN_THREAD_WAIT_MS = 5_000L

        internal fun defaultMainExecutor(): Executor = Executor { runnable ->
            val main = try {
                Looper.getMainLooper()
            } catch (_: Throwable) {
                null
            }
            if (main == null || Looper.myLooper() == main) {
                runnable.run()
            } else {
                Handler(main).post(runnable)
            }
        }

        internal fun clampPipAspectRatio(width: Int, height: Int): Rational =
            AndroidAppSceneHelpers.clampPipAspectRatio(width, height)

        internal fun parseBadgeCount(label: String?): Int =
            AndroidAppSceneHelpers.parseBadgeCount(label)

        internal fun displayInfoFromMetrics(
            displayId: Int,
            metrics: DisplayMetrics,
            isPrimary: Boolean,
        ): DisplayInfo = AndroidAppSceneHelpers.displayInfoFromMetrics(displayId, metrics, isPrimary)
    }
}
