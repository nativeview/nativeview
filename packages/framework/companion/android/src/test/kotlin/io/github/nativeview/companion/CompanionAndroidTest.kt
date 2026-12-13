package io.github.nativeview.companion

import android.content.Intent
import android.content.pm.ApplicationInfo
import android.net.Uri
import android.os.Bundle
import android.os.Looper
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import io.github.nativeview.android.NvAndroidFrameScheduler
import io.github.nativeview.camera.generated.NvCameraTables
import io.github.nativeview.compose.NvHostBridge
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvRuntimeHost
import io.github.nativeview.compose.NvSource
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.video.generated.NvVideoTables
import io.github.nativeview.webview.generated.NvWebviewTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import java.util.concurrent.Executor

internal class FakeCompanionBridge : CompanionBridgeOps {
    val events = ArrayList<String>()
    var nextHandle: Long = 100L
    var guestActive: Boolean = false
    var nextPollCount: Int = 0
    var lastErr: String = ""
    val openedUrls = ArrayList<String>()
    var attachedPrimaryRuntime: Long = 0L
    var attachedDevSheetRuntime: Long = 0L
    var httpRegisteredCount: Int = 0

    override fun create(dataRoot: String, allowLocalDev: Boolean): Long {
        val h = nextHandle++
        events.add("create:$h:$allowLocalDev")
        return h
    }

    override fun destroy(handle: Long) {
        events.add("destroy:$handle")
    }

    override fun attachPrimary(handle: Long, runtimeHandle: Long): Int {
        attachedPrimaryRuntime = runtimeHandle
        events.add("attachPrimary:$handle:$runtimeHandle")
        return NvRuntimeAbi.STATUS_OK
    }

    override fun attachDevSheet(handle: Long, runtimeHandle: Long): Int {
        attachedDevSheetRuntime = runtimeHandle
        events.add("attachDevSheet:$handle:$runtimeHandle")
        return NvRuntimeAbi.STATUS_OK
    }

    override fun openUrl(handle: Long, url: String): Int {
        openedUrls.add(url)
        guestActive = !url.equals("nv://home", ignoreCase = true)
        events.add("openUrl:$url")
        return NvRuntimeAbi.STATUS_OK
    }

    override fun goHome(handle: Long): Int {
        guestActive = false
        events.add("goHome:$handle")
        return NvRuntimeAbi.STATUS_OK
    }

    override fun reload(handle: Long): Int {
        events.add("reload:$handle")
        return NvRuntimeAbi.STATUS_OK
    }

    override fun isGuestActive(handle: Long): Boolean = guestActive

    override fun poll(handle: Long): Int {
        val n = nextPollCount
        nextPollCount = 0
        events.add("poll:$n")
        return n
    }

    override fun lastError(): String = lastErr

    override fun registerHttpHost(allowLocalDev: Boolean): Int {
        httpRegisteredCount += 1
        events.add("registerHttp:$allowLocalDev")
        return 0
    }

    override fun unregisterHttpHost(): Int {
        httpRegisteredCount -= 1
        events.add("unregisterHttp")
        return 0
    }
}

internal class FakeRuntimeHost(private val rawHandle: Long) : NvRuntimeHost {
    var closed: Boolean = false
    var renderCount: Int = 0
    var detachedCount: Int = 0
    var unpairedCount: Int = 0
    private var afterFrame: (() -> Unit)? = null

    override fun rawRuntimeHandle(): Long = if (closed) 0L else rawHandle
    override fun detachApp(): Int {
        detachedCount += 1
        return NvRuntimeAbi.STATUS_OK
    }

    override fun unpair(): Int {
        unpairedCount += 1
        return NvRuntimeAbi.STATUS_OK
    }

    override fun setFrameListener(listener: (SceneReader, NvResourceLookup) -> Unit) = Unit
    override fun setAfterFrameListener(listener: (() -> Unit)?) { afterFrame = listener }
    override fun setEmittedEventListener(listener: ((ByteArray) -> Unit)?) = Unit
    override fun start(source: NvSource): Int = NvRuntimeAbi.STATUS_OK
    override fun setViewport(widthDp: Float, heightDp: Float, density: Float): Int = NvRuntimeAbi.STATUS_OK
    override fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?): Int = NvRuntimeAbi.STATUS_OK
    override fun render(): Boolean {
        renderCount += 1
        afterFrame?.invoke()
        return true
    }

    override fun send(write: FrameHost.EventWriter): Int = NvRuntimeAbi.STATUS_OK
    override fun scrollBy(nodeId: Int, dxDp: Float, dyDp: Float): Int = NvRuntimeAbi.STATUS_OK
    override fun pressHit(xDp: Float, yDp: Float): Long = FrameHost.PRESS_HIT_UNKNOWN
    override fun setProps(binMap: ByteArray, outChanged: BooleanArray?): Int = NvRuntimeAbi.STATUS_OK
    override fun drainEmittedEvents(): ByteArray? = null
    override fun snapshotState(): ByteArray? = null
    override fun restoreState(state: ByteArray): Int = NvRuntimeAbi.STATUS_OK
    override fun saveStateFile(path: String, schemaVersion: Int): Int = NvRuntimeAbi.STATUS_OK
    override fun restoreStateFile(path: String, schemaVersion: Int): Int = NvRuntimeAbi.STATUS_OK
    override fun clearStateFile(path: String): Int = NvRuntimeAbi.STATUS_OK
    override fun saveFrame0File(path: String, appBuildId: Long, envHash: Long): Int = NvRuntimeAbi.STATUS_OK
    override fun bootFrame0File(path: String, appBuildId: Long, envHash: Long): Int = NvRuntimeAbi.STATUS_OK
    override fun bootFrame0Bytes(envelope: ByteArray, appBuildId: Long, envHash: Long): Int = NvRuntimeAbi.STATUS_OK
    override fun applyHotPatch(patch: ByteArray, outChanged: BooleanArray?): Int = NvRuntimeAbi.STATUS_OK
    override fun measureSurface(
        minWidthDp: Float,
        minHeightDp: Float,
        maxWidthDp: Float,
        maxHeightDp: Float,
        flags: Int,
    ): SurfaceMeasure? = null

    override fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int = NvRuntimeAbi.STATUS_OK
    override fun setHostCallbackBridge(bridge: NvHostBridge?): Int = NvRuntimeAbi.STATUS_OK
    override fun completeHostRequest(requestId: Long, hostStatus: Int, payload: ByteArray?): Int = NvRuntimeAbi.STATUS_OK
    override fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray?): Int = NvRuntimeAbi.STATUS_OK
    override fun publishHostChannel(channelId: Int, flags: Int, payload: ByteArray?): Int = NvRuntimeAbi.STATUS_OK
    override val dispatchIsSynchronous: Boolean = true
    override val lastError: String = ""
    override fun close() { closed = true }
}

class TestCompanionActivity : NvCompanionActivity() {
    override fun createCompanionBridge(): CompanionBridgeOps = activeBridge

    override fun createRuntimeHost(
        surfaceId: Int,
        widthDp: Float,
        heightDp: Float,
        density: Float,
        ownerExecutor: Executor,
        frameScheduler: NvAndroidFrameScheduler?,
    ): NvRuntimeHost {
        val h = FakeRuntimeHost(if (createdHosts.isEmpty()) PRIMARY_RAW_HANDLE else SHEET_RAW_HANDLE)
        createdHosts.add(h)
        return h
    }

    fun inspectModules(): CompanionModules? = companionModules
    fun inspectSession(): CompanionSession? = companionSession
    fun inspectPrimary(): io.github.nativeview.compose.NvSurfaceController? = primaryController
    fun inspectDevSheet(): io.github.nativeview.compose.NvSurfaceController? = devSheetController

    companion object {
        const val PRIMARY_RAW_HANDLE: Long = 0x1111L
        const val SHEET_RAW_HANDLE: Long = 0x2222L
        internal lateinit var activeBridge: FakeCompanionBridge
        internal val createdHosts = ArrayList<FakeRuntimeHost>()
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class CompanionAndroidTest {

    @Test
    fun deepLinkRouterExtractsCanonicalCompanionUrisAndRejectsUntrustedOnes() {
        val openIntent = Intent(
            Intent.ACTION_VIEW,
            Uri.parse("nv://open?url=https%3A%2F%2Fnativeview.org%2Fdocs%2Fmodules%2Fcamera"),
        )
        assertEquals(
            "nv://open?url=https%3A%2F%2Fnativeview.org%2Fdocs%2Fmodules%2Fcamera",
            DeepLinkRouter.extractUri(openIntent),
        )

        val pairIntent = Intent(
            Intent.ACTION_VIEW,
            Uri.parse("nv://pair?host=192.168.1.9&quic=7443&wss=7444&token=secret"),
        )
        assertEquals(
            "nv://pair?host=192.168.1.9&quic=7443&wss=7444&token=secret",
            DeepLinkRouter.extractUri(pairIntent),
        )

        val homeIntent = Intent(Intent.ACTION_VIEW, Uri.parse("nv://home"))
        assertEquals("nv://home", DeepLinkRouter.extractUri(homeIntent))

        val appLinkIntent = Intent(
            Intent.ACTION_VIEW,
            Uri.parse("https://nativeview.org/docs/modules/camera"),
        )
        assertEquals(
            "https://nativeview.org/docs/modules/camera",
            DeepLinkRouter.extractUri(appLinkIntent),
        )

        // Untrusted origins, file URIs, unknown nv:// hosts, and web-auth callbacks are ignored.
        assertNull(DeepLinkRouter.extractUri(Intent(Intent.ACTION_VIEW, Uri.parse("https://evil.example/x"))))
        assertNull(DeepLinkRouter.extractUri(Intent(Intent.ACTION_VIEW, Uri.parse("file:///etc/passwd"))))
        assertNull(DeepLinkRouter.extractUri(Intent(Intent.ACTION_VIEW, Uri.parse("nv://unknown"))))
        val authUri = Uri.parse("nv-auth://origin123/callback?code=abc")
        assertTrue(DeepLinkRouter.isWebAuthCallback(authUri))
        assertNull(DeepLinkRouter.extractUri(Intent(Intent.ACTION_VIEW, authUri)))

        // Loopback HTTP allowed only in explicit local dev mode.
        val localIntent = Intent(Intent.ACTION_VIEW, Uri.parse("http://127.0.0.1:8080/docs"))
        assertNull(DeepLinkRouter.extractUri(localIntent, allowLocalDev = false))
        assertEquals(
            "http://127.0.0.1:8080/docs",
            DeepLinkRouter.extractUri(localIntent, allowLocalDev = true),
        )

        // Legacy pair_connect / pair_token extras map into canonical nv://pair.
        val legacyPair = Intent().apply {
            putExtra("pair_connect", "wss://127.0.0.1:7444/pair")
            putExtra("pair_token", "tok123")
        }
        val routed = DeepLinkRouter.extractUri(legacyPair)
        assertTrue(routed != null && routed.startsWith("nv://pair?"))
        assertTrue(routed!!.contains("token=tok123"))
    }

    @Test
    fun shakeDetectorRequiresTwoPeaksWithinWindowAndRespectsCooldown() {
        var shakes = 0
        val detector = ShakeDetector(
            thresholdG = 2.7f,
            windowMs = 500L,
            cooldownMs = 1000L,
            requiredPeaks = 2,
            onShake = { shakes += 1 },
        )
        val g = ShakeDetector.GRAVITY_EARTH

        // Resting gravity (1g) never triggers.
        assertFalse(detector.processSample(0f, g, 0f, 100L))
        assertFalse(detector.processSample(Float.NaN, 0f, 0f, 150L))
        assertEquals(0, shakes)

        // Two spikes spaced too far apart (> 500ms) do not trigger.
        assertFalse(detector.processSample(3.0f * g, 0f, 0f, 1000L))
        assertFalse(detector.processSample(3.0f * g, 0f, 0f, 1600L))
        assertEquals(0, shakes)

        // Second spike within 500ms triggers once.
        assertTrue(detector.processSample(3.2f * g, 0f, 0f, 1800L))
        assertEquals(1, shakes)

        // Spikes inside 1000ms cooldown are suppressed.
        assertFalse(detector.processSample(3.5f * g, 0f, 0f, 2000L))
        assertFalse(detector.processSample(3.5f * g, 0f, 0f, 2200L))
        assertEquals(1, shakes)

        // After cooldown, a fresh two-peak shake triggers again.
        assertFalse(detector.processSample(3.0f * g, 0f, 0f, 3000L))
        assertTrue(detector.processSample(3.0f * g, 0f, 0f, 3200L))
        assertEquals(2, shakes)
    }

    @Test
    fun companionSessionWrapperGuardsLifecycleAndCloseIdempotency() {
        val fake = FakeCompanionBridge()
        val session = CompanionSession("/tmp/companion", allowLocalDev = true, bridge = fake)
        assertTrue(session.isOpen)
        assertEquals(NvRuntimeAbi.STATUS_OK, session.attachPrimary(42L))
        assertEquals(NvRuntimeAbi.STATUS_OK, session.attachDevSheet(99L))
        assertEquals(NvRuntimeAbi.STATUS_OK, session.openUrl("https://nativeview.org/docs"))
        assertTrue(session.isGuestActive())
        assertEquals(NvRuntimeAbi.STATUS_OK, session.reload())
        assertEquals(NvRuntimeAbi.STATUS_OK, session.goHome())
        assertFalse(session.isGuestActive())
        assertEquals(NvRuntimeAbi.STATUS_OK, session.detachDevSheet())

        session.close()
        session.close() // idempotent
        assertFalse(session.isOpen)
        assertEquals(NvRuntimeAbi.STATUS_INVALID_ARG, session.openUrl("nv://home"))
        assertEquals(1, fake.events.count { it.startsWith("destroy:") })
    }

    @Test
    fun companionActivityWiresModulesDeepLinksAndOrderedTeardown() {
        val fake = FakeCompanionBridge()
        TestCompanionActivity.activeBridge = fake
        TestCompanionActivity.createdHosts.clear()

        val launch = Intent(
            Intent.ACTION_VIEW,
            Uri.parse("nv://open?url=https%3A%2F%2Fnativeview.org%2Fdocs%2Fmodules%2Fcamera"),
        )
        val controller = Robolectric.buildActivity(TestCompanionActivity::class.java, launch).setup()
        val activity = controller.get()

        // Primary surface attached and initial deep link routed.
        assertEquals(TestCompanionActivity.PRIMARY_RAW_HANDLE, fake.attachedPrimaryRuntime)
        assertEquals(1, fake.httpRegisteredCount)
        assertEquals(
            listOf("nv://open?url=https%3A%2F%2Fnativeview.org%2Fdocs%2Fmodules%2Fcamera"),
            fake.openedUrls,
        )

        // All Companion Compose components (standard + video + webview + camera) are registered.
        val modules = activity.inspectModules()!!
        val registry = modules.composeRegistry()
        assertTrue(registry.size >= 26)
        assertEquals(NvVideoTables.VideoPlayer.KEY, VideoComposeComponent(modules.standardHosts.hosts.video).tableKey)
        assertEquals(NvWebviewTables.WebView.KEY, WebViewComposeComponent(modules.webViewHost).tableKey)
        assertEquals(NvCameraTables.CameraPreview.KEY, CameraPreviewComposeComponent(modules.cameraHost).tableKey)

        // App Link & nv://home via onNewIntent route cleanly; web-auth callback does not route as Companion URL.
        controller.newIntent(Intent(Intent.ACTION_VIEW, Uri.parse("https://nativeview.org/examples/studio")))
        controller.newIntent(Intent(Intent.ACTION_VIEW, Uri.parse("nv-auth://origin/cb?code=1")))
        controller.newIntent(Intent(Intent.ACTION_VIEW, Uri.parse("nv://home")))
        assertEquals(
            listOf(
                "nv://open?url=https%3A%2F%2Fnativeview.org%2Fdocs%2Fmodules%2Fcamera",
                "https://nativeview.org/examples/studio",
                "nv://home",
            ),
            fake.openedUrls,
        )

        // Detach/unpair hooks on NvSurfaceController work cleanly.
        assertTrue(activity.inspectPrimary()!!.detachApp())
        assertTrue(activity.inspectPrimary()!!.unpair())
        assertEquals(1, TestCompanionActivity.createdHosts[0].detachedCount)
        assertEquals(1, TestCompanionActivity.createdHosts[0].unpairedCount)

        // Poll triggers re-render when commands execute.
        fake.nextPollCount = 2
        val beforeRender = TestCompanionActivity.createdHosts[0].renderCount
        assertEquals(2, activity.pollCompanionCommands())
        assertTrue(TestCompanionActivity.createdHosts[0].renderCount > beforeRender)

        // Ordered destroy: lifecycle ON_DESTROY (Compose/AndroidView.onRelease) runs BEFORE
        // companionSession / controllers / companionModules close.
        var sessionOpenDuringOnDestroy = false
        var modulesPresentDuringOnDestroy = false
        var hostsAliveDuringOnDestroy = false
        activity.lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onDestroy(owner: LifecycleOwner) {
                sessionOpenDuringOnDestroy = activity.inspectSession()?.isOpen == true
                modulesPresentDuringOnDestroy = activity.inspectModules() != null
                hostsAliveDuringOnDestroy = TestCompanionActivity.createdHosts.none { it.closed }
            }
        })

        controller.pause().stop().destroy()
        assertTrue("session must remain open during lifecycle ON_DESTROY", sessionOpenDuringOnDestroy)
        assertTrue("modules must remain live during lifecycle ON_DESTROY", modulesPresentDuringOnDestroy)
        assertTrue("runtime hosts must remain open during lifecycle ON_DESTROY", hostsAliveDuringOnDestroy)
        assertTrue(TestCompanionActivity.createdHosts.all { it.closed })
        assertEquals(0, fake.httpRegisteredCount)
        val destroyIdx = fake.events.indexOfFirst { it.startsWith("destroy:") }
        val unregHttpIdx = fake.events.indexOfLast { it == "unregisterHttp" }
        assertTrue("destroy must happen before unregisterHttp", destroyIdx in 0 until unregHttpIdx)
    }

    @Test
    fun untrustedAllowLocalDevExtraIsIgnoredInNonDebuggableBuilds() {
        val appInfo = RuntimeEnvironment.getApplication().applicationInfo
        val savedFlags = appInfo.flags
        try {
            // Non-debuggable build MUST ignore EXTRA_ALLOW_LOCAL_DEV=true.
            appInfo.flags = savedFlags and ApplicationInfo.FLAG_DEBUGGABLE.inv()
            val fakeRelease = FakeCompanionBridge()
            TestCompanionActivity.activeBridge = fakeRelease
            TestCompanionActivity.createdHosts.clear()
            val spoofed = Intent(Intent.ACTION_VIEW, Uri.parse("http://127.0.0.1:8080/app")).apply {
                putExtra(DeepLinkRouter.EXTRA_ALLOW_LOCAL_DEV, true)
            }
            val relCtrl = Robolectric.buildActivity(TestCompanionActivity::class.java, spoofed).setup()
            assertTrue(fakeRelease.events.contains("registerHttp:false"))
            assertTrue(fakeRelease.events.any { it.startsWith("create:") && it.endsWith(":false") })
            assertTrue("loopback http URI must be rejected in non-debuggable build", fakeRelease.openedUrls.isEmpty())
            relCtrl.pause().stop().destroy()

            // Debuggable build honors EXTRA_ALLOW_LOCAL_DEV=true.
            appInfo.flags = savedFlags or ApplicationInfo.FLAG_DEBUGGABLE
            val fakeDebug = FakeCompanionBridge()
            TestCompanionActivity.activeBridge = fakeDebug
            TestCompanionActivity.createdHosts.clear()
            val dbgCtrl = Robolectric.buildActivity(TestCompanionActivity::class.java, spoofed).setup()
            assertTrue(fakeDebug.events.contains("registerHttp:true"))
            assertTrue(fakeDebug.events.any { it.startsWith("create:") && it.endsWith(":true") })
            assertEquals(listOf("http://127.0.0.1:8080/app"), fakeDebug.openedUrls)
            dbgCtrl.pause().stop().destroy()
        } finally {
            appInfo.flags = savedFlags
        }
    }

    @Test
    fun activityRecreationDoesNotReopenConsumedInitialLaunchUri() {
        val fake = FakeCompanionBridge()
        TestCompanionActivity.activeBridge = fake
        TestCompanionActivity.createdHosts.clear()

        val launch = Intent(Intent.ACTION_VIEW, Uri.parse("https://nativeview.org/docs/start"))
        val first = Robolectric.buildActivity(TestCompanionActivity::class.java, launch).setup()
        assertEquals(listOf("https://nativeview.org/docs/start"), fake.openedUrls)

        val savedState = Bundle()
        first.saveInstanceState(savedState)
        first.pause().stop().destroy()

        // Recreate Activity with the same launch Intent + savedInstanceState: must NOT re-open URI.
        val recreated = Robolectric.buildActivity(TestCompanionActivity::class.java, launch)
            .create(savedState)
            .start()
            .resume()
        assertEquals(listOf("https://nativeview.org/docs/start"), fake.openedUrls)
        recreated.pause().stop().destroy()
    }

    @Test
    fun webAuthIsolationExtraValidationAndPairQueryBoundaries() {
        // nv-auth:// carrying malicious Companion extras must NEVER navigate Companion.
        val spoofedAuth = Intent(Intent.ACTION_VIEW, Uri.parse("nv-auth://origin/cb?code=xyz")).apply {
            putExtra(DeepLinkRouter.EXTRA_COMPANION_URL, "https://nativeview.org/docs")
            putExtra("pair_connect", "wss://127.0.0.1:7444/pair")
        }
        assertNull(DeepLinkRouter.extractUri(spoofedAuth, allowLocalDev = true))

        val fake = FakeCompanionBridge()
        TestCompanionActivity.activeBridge = fake
        TestCompanionActivity.createdHosts.clear()
        val ctrl = Robolectric.buildActivity(TestCompanionActivity::class.java, Intent()).setup()
        ctrl.newIntent(spoofedAuth)
        assertTrue("spoofed nv-auth intent must never open Companion URL", fake.openedUrls.isEmpty())

        // FileProvider unavailable in unit tests -> createTempCaptureUri returns null (never file://).
        assertNull(ctrl.get().inspectModules()!!.createTempCaptureUri(0))
        ctrl.pause().stop().destroy()

        // EXTRA_COMPANION_URL must enforce APP_LINK_HOST or nv:// (reject arbitrary https://).
        val evilExtra = Intent().apply {
            putExtra(DeepLinkRouter.EXTRA_COMPANION_URL, "https://evil.example/payload")
        }
        assertNull(DeepLinkRouter.extractUri(evilExtra, allowLocalDev = true))
        val userInfoExtra = Intent().apply {
            putExtra(DeepLinkRouter.EXTRA_COMPANION_URL, "https://evil@nativeview.org/docs")
        }
        assertNull(DeepLinkRouter.extractUri(userInfoExtra, allowLocalDev = true))
        val validAppLinkExtra = Intent().apply {
            putExtra(DeepLinkRouter.EXTRA_COMPANION_URL, "https://docs.nativeview.org/guides")
        }
        assertEquals("https://docs.nativeview.org/guides", DeepLinkRouter.extractUri(validAppLinkExtra))
        val validNvOpenExtra = Intent().apply {
            putExtra(DeepLinkRouter.EXTRA_COMPANION_URL, "nv://open?url=https%3A%2F%2Fexample.com")
        }
        assertEquals("nv://open?url=https%3A%2F%2Fexample.com", DeepLinkRouter.extractUri(validNvOpenExtra))

        // Pair extra URI respects exact query key boundaries and fragments.
        val similarKey = Intent().apply {
            putExtra("pair_connect", "nv://pair?my_token=ignored")
            putExtra("pair_token", "real_tok")
        }
        val similarUri = Uri.parse(DeepLinkRouter.extractUri(similarKey))
        assertEquals("ignored", similarUri.getQueryParameter("my_token"))
        assertEquals("real_tok", similarUri.getQueryParameter("token"))

        val fragmentToken = Intent().apply {
            putExtra("pair_connect", "nv://pair?host=127.0.0.1#token=fake")
            putExtra("pair_token", "real_tok")
        }
        val fragUri = Uri.parse(DeepLinkRouter.extractUri(fragmentToken))
        assertEquals("real_tok", fragUri.getQueryParameter("token"))
        assertEquals("token=fake", fragUri.fragment)

        val existingToken = Intent().apply {
            putExtra("pair_connect", "nv://pair?host=127.0.0.1&token=keep")
            putExtra("pair_token", "override")
        }
        val keepUri = Uri.parse(DeepLinkRouter.extractUri(existingToken))
        assertEquals("keep", keepUri.getQueryParameter("token"))

        val spoofedHost = Intent().apply {
            putExtra("pair_connect", "nv://pair-evil?host=127.0.0.1")
            putExtra("pair_token", "tok")
        }
        val wrapped = Uri.parse(DeepLinkRouter.extractUri(spoofedHost))
        assertEquals("pair", wrapped.host)
        assertEquals("nv://pair-evil?host=127.0.0.1", wrapped.getQueryParameter("endpoint"))
    }

    @Test
    fun onPauseCancelsPendingShakeRunnable() {
        val fake = FakeCompanionBridge()
        TestCompanionActivity.activeBridge = fake
        TestCompanionActivity.createdHosts.clear()

        val ctrl = Robolectric.buildActivity(TestCompanionActivity::class.java, Intent()).setup()
        val activity = ctrl.get()
        assertFalse(activity.isDevSheetVisible())

        // Queue shake runnable on main looper, pause before it executes, then drain looper.
        val looper = Shadows.shadowOf(Looper.getMainLooper())
        looper.pause()
        activity.postShakeForTest()
        ctrl.pause()
        looper.idle()
        assertFalse("onPause must remove queued showDevSheetRunnable", activity.isDevSheetVisible())

        ctrl.stop().destroy()
    }
}
