package io.github.nativeview.companion

import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.res.Configuration
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.nativeview.android.NvAndroidFrameScheduler
import io.github.nativeview.compose.NativeRuntimeHost
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvRuntimeHost
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.haptics.compose.BindComposeHaptics
import io.github.nativeview.host.generated.NvRuntimeAbi
import java.io.File
import java.util.concurrent.Executor

/**
 * Android Companion Shell `ComponentActivity` hosting:
 * - Primary [NvSurfaceController] attached to `CompanionController` via `nativeAttachPrimary`.
 * - Secondary host-isolated Dev Sheet [NvSurfaceController] attached via `nativeAttachDevSheet`
 *   inside a Compose `ModalBottomSheet` opened by a [ShakeDetector] (`TYPE_ACCELEROMETER`).
 * - Deep-link routing for `nv://open`, `nv://pair`, `nv://home`, and `https://nativeview.org/...`
 *   App Links via [DeepLinkRouter].
 * - Full Companion module registration via [CompanionModules] (`video`, `webview`, `camera` with
 *   `PreviewView` + Y-plane QR scan, `media-picker`, `notifications`, `share`, `web-auth`, `http`).
 */
open class NvCompanionActivity : ComponentActivity() {
    protected var primaryController: NvSurfaceController? = null
        private set
    protected var devSheetController: NvSurfaceController? = null
        private set
    protected var companionSession: CompanionSession? = null
        private set
    protected var companionModules: CompanionModules? = null
        private set

    private var devSheetVisible by mutableStateOf(false)
    private var devSheetAttached: Boolean = false
    private var allowLocalDev: Boolean = false
    private var shakeDetector: ShakeDetector? = null
    private var mainHandler: Handler? = null
    private var pollScheduled: Boolean = false
    private var initialIntentConsumed: Boolean = false
    private var destroyed: Boolean = false

    private val pollRunnable = Runnable {
        pollScheduled = false
        if (!destroyed) pollCompanionCommands()
    }

    private val showDevSheetRunnable = Runnable {
        if (!destroyed) showDevSheet()
    }

    /** Override in subclasses or tests to supply an alternate [CompanionBridgeOps]. */
    protected open fun createCompanionBridge(): CompanionBridgeOps = NvCompanionBridge

    /** Override in subclasses or tests to supply a custom [NvRuntimeHost] factory. */
    protected open fun createRuntimeHost(
        surfaceId: Int,
        widthDp: Float,
        heightDp: Float,
        density: Float,
        ownerExecutor: Executor,
        frameScheduler: NvAndroidFrameScheduler?,
    ): NvRuntimeHost = NativeRuntimeHost(surfaceId, widthDp, heightDp, density, ownerExecutor, frameScheduler)

    /** Override to enable loopback `http://` loading by default for local dev builds. */
    protected open fun defaultAllowLocalDev(): Boolean = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        window.setSoftInputMode(
            WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING or
                WindowManager.LayoutParams.SOFT_INPUT_STATE_HIDDEN,
        )

        val bridge = createCompanionBridge()
        allowLocalDev = resolveAllowLocalDev(intent)
        initialIntentConsumed = savedInstanceState?.getBoolean(STATE_INITIAL_INTENT_CONSUMED, false) ?: false

        val modules = CompanionModules(
            activity = this,
            savedInstanceState = savedInstanceState,
            initialIntent = intent,
            allowLocalDev = allowLocalDev,
            companionBridge = bridge,
        )
        companionModules = modules

        val metrics = resources.displayMetrics
        val density = if (metrics.density > 0f) metrics.density else 1f
        val widthDp = if (metrics.widthPixels > 0) metrics.widthPixels / density else 412f
        val heightDp = if (metrics.heightPixels > 0) metrics.heightPixels / density else 915f
        val handler = Handler(Looper.getMainLooper())
        mainHandler = handler
        val ownerExecutor = Executor { handler.post(it) }
        val registry: NvComposeComponentRegistry = modules.composeRegistry()

        val primaryId = modules.surfaceId()
        val primaryScheduler = NvAndroidFrameScheduler(handler, this)
        val primaryHost = createRuntimeHost(primaryId, widthDp, heightDp, density, ownerExecutor, primaryScheduler)
        val primary = NvSurfaceController(primaryHost, registry)
        primaryController = primary

        val sheetHost = createRuntimeHost(
            primaryId + DEV_SHEET_SURFACE_OFFSET,
            widthDp,
            (heightDp * 0.6f).coerceAtLeast(320f),
            density,
            ownerExecutor,
            NvAndroidFrameScheduler(handler, this),
        )
        val sheet = NvSurfaceController(sheetHost, registry)
        devSheetController = sheet

        val dataRoot = File(filesDir, "nv_companion").apply { mkdirs() }.absolutePath
        val session = CompanionSession(dataRoot = dataRoot, allowLocalDev = allowLocalDev, bridge = bridge)
        companionSession = session

        val rawPrimary = primary.rawRuntimeHandle()
        if (session.isOpen && rawPrimary != 0L) {
            val st = session.attachPrimary(rawPrimary)
            if (st == NvRuntimeAbi.STATUS_OK) {
                primary.render()
            }
        }

        // Poll UI-initiated Companion commands (`CompanionLauncherApp` / `QrScannerPanel` / `DevSheetApp`)
        // whenever either surface finishes delivering a frame without clobbering overlay-focus hooks.
        primary.onAfterFrame = { schedulePoll() }
        sheet.onAfterFrame = { schedulePoll() }

        if (!initialIntentConsumed) {
            initialIntentConsumed = true
            DeepLinkRouter.extractUri(intent, allowLocalDev)?.let { uri -> openCompanionUrl(uri) }
        }

        shakeDetector = ShakeDetector {
            handler.removeCallbacks(showDevSheetRunnable)
            handler.post(showDevSheetRunnable)
        }

        setContent {
            BindComposeHaptics(modules.standardHosts.hosts.haptics)
            CompanionHost(
                primaryController = primary,
                devSheetVisible = devSheetVisible,
                devSheetController = devSheetController,
                onAttachDevSheet = { controller -> attachDevSheet(controller) },
                onDetachDevSheet = { detachDevSheet() },
                onDismissDevSheet = { hideDevSheet() },
            )
        }

        window.decorView.post {
            if (primary.error != null) {
                modules.splash.forceHide()
            } else {
                modules.splash.notifyFirstFrame()
            }
        }
    }

    /** Routes any canonical Companion URI (`nv://open`, `nv://pair`, `nv://home`, `https://...`). */
    fun openCompanionUrl(url: String): Boolean {
        val session = companionSession ?: return false
        val st = session.openUrl(url)
        if (st == NvRuntimeAbi.STATUS_OK) {
            primaryController?.render()
            return true
        }
        return false
    }

    /** Returns the primary surface to `CompanionLauncherApp`. */
    fun goHome(): Boolean {
        val session = companionSession ?: return false
        val st = session.goHome()
        if (st == NvRuntimeAbi.STATUS_OK) {
            primaryController?.render()
            return true
        }
        return false
    }

    /** Reloads the active WASM guest or reconnects the active `nv://pair` session. */
    fun reloadGuest(): Boolean {
        val session = companionSession ?: return false
        val st = session.reload()
        if (st == NvRuntimeAbi.STATUS_OK) {
            primaryController?.render()
            return true
        }
        return false
    }

    /** Opens the host-isolated Dev Sheet modal bottom sheet. */
    fun showDevSheet() {
        devSheetVisible = true
    }

    /** Closes the host-isolated Dev Sheet modal bottom sheet and detaches its surface. */
    fun hideDevSheet() {
        devSheetVisible = false
        detachDevSheet()
    }

    internal fun isDevSheetVisible(): Boolean = devSheetVisible

    internal fun postShakeForTest() {
        val h = mainHandler ?: return
        h.removeCallbacks(showDevSheetRunnable)
        h.post(showDevSheetRunnable)
    }

    /** Drains queued Companion UI commands on the owner thread and triggers a re-render if needed. */
    fun pollCompanionCommands(): Int {
        val session = companionSession ?: return 0
        val count = session.poll()
        if (count > 0) {
            primaryController?.render()
            if (devSheetVisible) devSheetController?.render()
        }
        return count
    }

    private fun attachDevSheet(controller: NvSurfaceController) {
        if (devSheetAttached) return
        val session = companionSession ?: return
        val raw = controller.rawRuntimeHandle()
        if (session.isOpen && raw != 0L) {
            val st = session.attachDevSheet(raw)
            if (st == NvRuntimeAbi.STATUS_OK) {
                devSheetAttached = true
                controller.render()
            }
        }
    }

    private fun detachDevSheet() {
        if (!devSheetAttached) return
        devSheetAttached = false
        companionSession?.detachDevSheet()
    }

    private fun resolveAllowLocalDev(launchIntent: Intent?): Boolean {
        val base = defaultAllowLocalDev()
        val isDebuggable = (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE) != 0
        if (!isDebuggable) return base
        return launchIntent?.getBooleanExtra(DeepLinkRouter.EXTRA_ALLOW_LOCAL_DEV, base) ?: base
    }

    private fun schedulePoll() {
        if (destroyed || pollScheduled) return
        val h = mainHandler ?: return
        pollScheduled = true
        h.post(pollRunnable)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (DeepLinkRouter.isWebAuthCallback(intent.data)) {
            companionModules?.onNewIntent(intent)
            return
        }
        setIntent(intent)
        companionModules?.onNewIntent(intent)
        DeepLinkRouter.extractUri(intent, allowLocalDev)?.let { uri -> openCompanionUrl(uri) }
    }

    override fun onResume() {
        super.onResume()
        companionModules?.onResume()
        shakeDetector?.start(this)
        schedulePoll()
    }

    override fun onPause() {
        shakeDetector?.stop()
        mainHandler?.removeCallbacks(showDevSheetRunnable)
        companionModules?.onPause()
        super.onPause()
    }

    @Deprecated("Deprecated in Java")
    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<String>,
        grantResults: IntArray,
    ) {
        if (companionModules?.onRequestPermissionsResult(requestCode, permissions, grantResults) == true) {
            return
        }
        @Suppress("DEPRECATION")
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
    }

    @Suppress("DEPRECATION", "OVERRIDE_DEPRECATION")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (companionModules?.standardHosts?.hosts?.share?.onActivityResult(requestCode, resultCode, data) != true) {
            super.onActivityResult(requestCode, resultCode, data)
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(STATE_INITIAL_INTENT_CONSUMED, initialIntentConsumed)
        companionModules?.onSaveInstanceState(outState)
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        companionModules?.onConfigurationChanged(newConfig)
    }

    override fun onDestroy() {
        destroyed = true
        mainHandler?.removeCallbacks(pollRunnable)
        mainHandler?.removeCallbacks(showDevSheetRunnable)
        pollScheduled = false
        shakeDetector?.stop()
        shakeDetector = null

        // Strict teardown order:
        // 1. Run `super.onDestroy()` first so Jetpack Compose disposes the composition and runs
        //    `DisposableEffect.onDispose` / `AndroidView.onRelease` (camera/video/webview) while
        //    module hosts and the Companion session are still alive.
        super.onDestroy()
        mainHandler?.removeCallbacks(pollRunnable)
        mainHandler?.removeCallbacks(showDevSheetRunnable)
        // 2. Detach Dev Sheet & destroy CompanionSession so `WasmGuestApp` / `LauncherApp` drop
        //    cleanly while runtimes are still valid.
        detachDevSheet()
        companionSession?.close()
        companionSession = null
        // 3. Close both runtime surfaces so all `HostOpsKeepAlive` leases reach 0.
        devSheetController?.close()
        devSheetController = null
        primaryController?.close()
        primaryController = null
        // 4. Unregister all Direct-FFI hosts and OS modules cleanly without deadlock.
        companionModules?.close()
        companionModules = null
    }

    companion object {
        private const val DEV_SHEET_SURFACE_OFFSET: Int = 10_000
        private const val STATE_INITIAL_INTENT_CONSUMED: String = "nv_companion_initial_intent_consumed"
    }
}
