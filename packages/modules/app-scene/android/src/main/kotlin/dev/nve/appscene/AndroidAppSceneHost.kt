package dev.nve.appscene

import android.app.Activity
import android.app.Dialog
import android.app.PictureInPictureParams
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.hardware.display.DisplayManager
import android.os.Build
import android.util.DisplayMetrics
import android.util.Rational
import android.view.Display
import android.view.Gravity
import android.view.ViewGroup
import android.widget.FrameLayout
import dev.nve.host.WireCodec
import dev.nve.hybrid.AppPresence
import dev.nve.hybrid.AppSceneCapabilities
import dev.nve.hybrid.AppSceneHostBridge
import dev.nve.hybrid.DismissPolicy
import dev.nve.hybrid.DisplayInfo
import dev.nve.hybrid.FlyoutAnchorKind
import dev.nve.hybrid.FlyoutReanchorSpec
import dev.nve.hybrid.HybridAppSceneHost
import dev.nve.hybrid.SceneState
import dev.nve.hybrid.ScreenRect
import dev.nve.hybrid.SurfaceLifecycleKind
import dev.nve.hybrid.SurfaceOpenSpec
import dev.nve.hybrid.SurfaceRole
import java.lang.ref.WeakReference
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
 * Native Android Direct-FFI `app-scene` leaf (`NVE_MOD_APP_SCENE_SERVICE_ID = 0x001A`) backed by:
 * - Honest tablet/foldable/DeX/ChromeOS/multi-window detection for `supportsMultiSurface`.
 * - `FLAG_ACTIVITY_LAUNCH_ADJACENT | FLAG_ACTIVITY_NEW_TASK` for `Secondary` scenes.
 * - `Activity.enterPictureInPictureMode` for `PictureInPicture`.
 * - Native bottom-sheet presentation for `Sheet`.
 * - `DisplayManager.getDisplays()` for `listDisplays()`.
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
) : HybridAppSceneHost {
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
        activityRef = activity?.let { WeakReference(it) }
    }

    fun attachEventSink(sinkFnPtr: Long) {
        eventSinkFnPtr = sinkFnPtr
    }

    fun detachEventSink() {
        eventSinkFnPtr = 0L
    }

    override fun capabilities(surfaceToken: Long): AppSceneCapabilities {
        val multiSurface = detectSupportsMultiSurface()
        return AppSceneCapabilities(
            supportsMultiSurface = multiSurface,
            supportsAccessoryMode = false,
            supportsAnchoredFlyout = multiSurface,
            supportsStatusItemAnchor = false,
            supportsGlobalPositioning = false,
            supportsSheet = true,
            supportsPip = true,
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
        validateBadge(label)
        val count = parseBadgeCount(label)
        lastBadgeLabel = label
        lastBadgeCount = count
        val helper = badgeHelper
        if (helper != null) {
            helper.setBadge(appContext, label, count)
            return
        }
        dispatchLauncherBadgeBroadcast(appContext, count)
    }

    override fun requestAppQuit(surfaceToken: Long) {
        val act = currentActivity()
            ?: throw WireCodec.DirectException(
                WireCodec.ModStatus.UNSUPPORTED.code,
                "no attached Activity to quit",
            )
        act.finishAffinity()
    }

    override fun openSurface(surfaceToken: Long, spec: SurfaceOpenSpec): Int {
        validateOpenSpec(spec)
        return openOrReuse(surfaceToken, spec)
    }

    override fun toggleSurface(surfaceToken: Long, spec: SurfaceOpenSpec): Int? {
        validateOpenSpec(spec)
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
        val rec = synchronized(lock) {
            surfaces[surfaceId]
                ?: throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "surface $surfaceId not found",
                )
        }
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
        validateTitle(title)
        val rec = requireSurface(surfaceId)
        synchronized(lock) { rec.title = title }
        if (rec.role == SurfaceRole.Primary) {
            currentActivity()?.title = title
        }
    }

    override fun setSurfaceBounds(surfaceToken: Long, surfaceId: Int, bounds: ScreenRect) {
        validateRect(bounds, requirePositive = true, label = "bounds")
        val rec = requireSurface(surfaceId)
        synchronized(lock) { rec.bounds = bounds }
    }

    override fun setSurfaceState(surfaceToken: Long, surfaceId: Int, state: SceneState) {
        val rec = requireSurface(surfaceId)
        val changed = synchronized(lock) {
            if (rec.state == state) false else {
                rec.state = state
                true
            }
        }
        if (state == SceneState.Hibernated) {
            dismissPlatformUi(surfaceId)
        }
        if (changed) {
            emitState(surfaceToken, surfaceId, state)
        }
    }

    override fun reanchorFlyout(surfaceToken: Long, spec: FlyoutReanchorSpec) {
        if (spec.surfaceId <= 0) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "surface_id must be non-zero")
        }
        if (spec.anchorKind == FlyoutAnchorKind.None) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "anchor_kind must not be None")
        }
        if (spec.anchorKind == FlyoutAnchorKind.StatusItem) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.UNSUPPORTED.code,
                "Android does not support StatusItem flyout anchoring",
            )
        }
        val rec = requireSurface(spec.surfaceId)
        if (rec.role != SurfaceRole.AnchoredFlyout) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "surface ${spec.surfaceId} is not an AnchoredFlyout",
            )
        }
        val anchor = spec.anchorRect
            ?: throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "anchor_rect required")
        validateRect(anchor, requirePositive = false, label = "anchor_rect")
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
        if (displays.isEmpty()) {
            val metrics = appContext.resources.displayMetrics
            return listOf(displayInfoFromMetrics(1, metrics, isPrimary = true))
        }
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
            val isPrimary = display.displayId == Display.DEFAULT_DISPLAY || idx == 0
            displayInfoFromMetrics(display.displayId + 1, effectiveMetrics, isPrimary)
        }
    }

    private fun openOrReuse(surfaceToken: Long, spec: SurfaceOpenSpec): Int {
        // Check capability before mutating state.
        when (spec.role) {
            SurfaceRole.AnchoredFlyout -> {
                if (spec.anchorKind == FlyoutAnchorKind.StatusItem) {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.UNSUPPORTED.code,
                        "Android has no desktop status-item anchor",
                    )
                }
            }
            SurfaceRole.Secondary, SurfaceRole.FloatingPanel -> {
                if (!detectSupportsMultiSurface()) {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.UNSUPPORTED.code,
                        "device is not in multi-window/tablet/desktop mode",
                    )
                }
            }
            SurfaceRole.Primary, SurfaceRole.PictureInPicture, SurfaceRole.Sheet -> {}
        }

        val reused = synchronized(lock) {
            if (spec.singleton) {
                val id = singletons[spec.surfaceKey]
                val rec = id?.let { surfaces[it] }
                if (rec != null) {
                    val wasHibernated = rec.state == SceneState.Hibernated
                    if (wasHibernated) rec.state = SceneState.Normal
                    Pair(rec.id, wasHibernated)
                } else {
                    null
                }
            } else {
                null
            }
        }
        if (reused != null) {
            if (reused.second) {
                emitState(surfaceToken, reused.first, SceneState.Normal)
                emitLifecycle(surfaceToken, reused.first, SurfaceLifecycleKind.Shown)
            }
            emitLifecycle(surfaceToken, reused.first, SurfaceLifecycleKind.Focused)
            return reused.first
        }

        val allocatedId = synchronized(lock) {
            val id = nextSurfaceId++
            val rec = SurfaceRecord(
                id = id,
                key = spec.surfaceKey,
                singleton = spec.singleton,
                role = spec.role,
                title = spec.title,
                bounds = spec.initialBounds,
                hibernateOnDismiss = spec.hibernateOnDismiss,
            )
            surfaces[id] = rec
            if (spec.singleton) {
                singletons[spec.surfaceKey] = id
            }
            id
        }

        try {
            realizeSurface(surfaceToken, allocatedId, spec)
        } catch (t: Throwable) {
            synchronized(lock) {
                surfaces.remove(allocatedId)
                if (spec.singleton && singletons[spec.surfaceKey] == allocatedId) {
                    singletons.remove(spec.surfaceKey)
                }
            }
            throw t
        }
        emitLifecycle(surfaceToken, allocatedId, SurfaceLifecycleKind.Opened)
        return allocatedId
    }

    private fun realizeSurface(surfaceToken: Long, surfaceId: Int, spec: SurfaceOpenSpec) {
        when (spec.role) {
            SurfaceRole.Primary -> {
                if (spec.title.isNotEmpty()) {
                    currentActivity()?.title = spec.title
                }
            }
            SurfaceRole.Secondary, SurfaceRole.FloatingPanel -> {
                val act = currentActivity()
                    ?: throw WireCodec.DirectException(
                        WireCodec.ModStatus.UNSUPPORTED.code,
                        "no attached Activity for Secondary surface launch",
                    )
                val intent = Intent(act, act.javaClass).apply {
                    addFlags(Intent.FLAG_ACTIVITY_LAUNCH_ADJACENT or Intent.FLAG_ACTIVITY_NEW_TASK)
                    putExtra(EXTRA_NVE_SURFACE_ID, surfaceId)
                    putExtra(EXTRA_NVE_SURFACE_KEY, spec.surfaceKey)
                    putExtra(EXTRA_NVE_SURFACE_TITLE, spec.title)
                }
                val launcher = secondaryLauncher
                if (launcher != null) {
                    launcher(act, intent)
                } else {
                    act.startActivity(intent)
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
                    custom(act, spec.initialBounds.width, spec.initialBounds.height)
                } else {
                    enterActivityPip(act, spec.initialBounds.width, spec.initialBounds.height)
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
                val transientDismiss = spec.dismiss == DismissPolicy.Transient
                val presenter = sheetPresenter
                if (presenter != null) {
                    presenter.presentSheet(act, surfaceId, spec.title, transientDismiss) {
                        removeSurface(surfaceToken, surfaceId)
                    }
                } else {
                    presentDefaultBottomSheetDialog(act, surfaceToken, surfaceId, transientDismiss)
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
            val stillOpen = synchronized(lock) {
                dialogs.remove(surfaceId)
                surfaces.containsKey(surfaceId)
            }
            if (stillOpen) {
                removeSurface(surfaceToken, surfaceId)
            }
        }
        synchronized(lock) { dialogs[surfaceId] = dialog }
        dialog.show()
    }

    private fun dismissPlatformUi(surfaceId: Int) {
        sheetPresenter?.dismissSheet(surfaceId)
        val dlg = synchronized(lock) { dialogs.remove(surfaceId) }
        if (dlg != null && dlg.isShowing) {
            try {
                dlg.dismiss()
            } catch (_: Throwable) {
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
        val pm = appContext.packageManager
        return pm.hasSystemFeature(PackageManager.FEATURE_PC) ||
            pm.hasSystemFeature("org.chromium.arc") ||
            pm.hasSystemFeature("org.chromium.arc.device_management")
    }

    private fun enterActivityPip(activity: Activity, width: Float, height: Float): Boolean {
        return try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                val w = width.roundToInt().coerceAtLeast(1)
                val h = height.roundToInt().coerceAtLeast(1)
                // Android PictureInPictureParams restricts aspect ratio to [1/2.39, 2.39/1].
                val clampedRatio = clampPipAspectRatio(w, h)
                val params = PictureInPictureParams.Builder()
                    .setAspectRatio(clampedRatio)
                    .build()
                activity.enterPictureInPictureMode(params)
            } else {
                @Suppress("DEPRECATION")
                activity.enterPictureInPictureMode()
                true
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
        const val EXTRA_NVE_SURFACE_ID = "dev.nve.app_scene.SURFACE_ID"
        const val EXTRA_NVE_SURFACE_KEY = "dev.nve.app_scene.SURFACE_KEY"
        const val EXTRA_NVE_SURFACE_TITLE = "dev.nve.app_scene.SURFACE_TITLE"
        const val ACTION_UPDATE_BADGE = "android.intent.action.BADGE_COUNT_UPDATE"
        const val LARGE_SCREEN_MIN_SW_DP = 600

        internal fun clampPipAspectRatio(width: Int, height: Int): Rational =
            AndroidAppSceneHelpers.clampPipAspectRatio(width, height)

        internal fun parseBadgeCount(label: String?): Int =
            AndroidAppSceneHelpers.parseBadgeCount(label)

        internal fun displayInfoFromMetrics(
            displayId: Int,
            metrics: DisplayMetrics,
            isPrimary: Boolean,
        ): DisplayInfo = AndroidAppSceneHelpers.displayInfoFromMetrics(displayId, metrics, isPrimary)

        private fun dispatchLauncherBadgeBroadcast(context: Context, count: Int) =
            AndroidAppSceneHelpers.dispatchLauncherBadgeBroadcast(context, ACTION_UPDATE_BADGE, count)

        private fun validateBadge(label: String?) = AndroidAppSceneHelpers.validateBadge(label)

        private fun validateTitle(title: String) = AndroidAppSceneHelpers.validateTitle(title)

        private fun validateRect(rect: ScreenRect, requirePositive: Boolean, label: String) =
            AndroidAppSceneHelpers.validateRect(rect, requirePositive, label)

        private fun validateOpenSpec(spec: SurfaceOpenSpec) = AndroidAppSceneHelpers.validateOpenSpec(spec)
    }
}
