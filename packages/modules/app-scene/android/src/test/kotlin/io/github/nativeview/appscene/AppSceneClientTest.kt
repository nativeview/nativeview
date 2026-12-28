package io.github.nativeview.appscene

import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.AppPresence
import io.github.nativeview.hybrid.AppProgress
import io.github.nativeview.hybrid.AppSceneCapabilities
import io.github.nativeview.hybrid.AppSceneClient
import io.github.nativeview.hybrid.AppSceneDirectConstants
import io.github.nativeview.hybrid.DisplayInfo
import io.github.nativeview.hybrid.SceneState
import io.github.nativeview.hybrid.ScreenRect
import io.github.nativeview.hybrid.SurfaceBoundsUpdate
import io.github.nativeview.hybrid.SurfaceLifecycleKind
import io.github.nativeview.hybrid.SurfaceOpenSpec
import io.github.nativeview.hybrid.SurfaceRole
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.CopyOnWriteArrayList

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class AppSceneClientTest {
    @After
    fun tearDown() {
        NvServiceRegistry.clear()
    }

    @Test
    fun inProcessAndroidHostAndDefaultRegistryWork() {
        NvServiceRegistry.clear()
        val host = AndroidAppSceneHost(context = ApplicationProvider.getApplicationContext())
        try {
            NvServiceRegistry.registerProvider(AppSceneDirectConstants.SERVICE_ID, host)
            val client = AppSceneClient()

            client.setAppProgress(AppProgress.Error(255))
            client.setAppProgress(AppProgress.Indeterminate)
            client.setAppProgress(AppProgress.Clear)
            val caps = client.capabilities()
            assertTrue(caps.supportsSheet)
            val displays = client.listDisplays()
            assertTrue(displays.isNotEmpty())

            val sid = client.openSurface(
                SurfaceOpenSpec(
                    surfaceKey = "main",
                    singleton = true,
                    role = SurfaceRole.Primary,
                    title = "Main",
                    initialBounds = ScreenRect(0f, 0f, 412f, 915f),
                    flags = 0x3,
                )
            )
            assertTrue(sid > 0)
            client.setSurfaceTitle(sid, "Renamed")
            client.closeSurface(sid, true)
        } finally {
            host.close()
        }
    }

    @Test
    fun wireTransportAndEventFlowsCoverAllEventsFanOutAndUnsubscribe() = runBlocking {
        val listeners = CopyOnWriteArrayList<NvTransport.EventListener>()
        val transport = object : NvTransport {
            override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
                require(serviceId == AppSceneDirectConstants.SERVICE_ID)
                val w = WireCodec.Writer()
                when (methodId) {
                    AppSceneDirectConstants.METHOD_CAPABILITIES ->
                        AppSceneCapabilities(supportsMultiSurface = true).encodeWire(w)
                    AppSceneDirectConstants.METHOD_OPEN_SURFACE -> w.putU32(42)
                    else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown")
                }
                return w.toByteArray()
            }

            override fun invokeAsync(
                serviceId: Int,
                methodId: Int,
                request: ByteArray,
                onComplete: NvTransport.Completion,
            ): NvTransport.CancelHandle {
                onComplete.onComplete(WireCodec.ModStatus.UNSUPPORTED.code, null)
                return NvTransport.CancelHandle {}
            }

            override fun subscribeEvents(
                serviceId: Int,
                listener: NvTransport.EventListener,
            ): NvTransport.EventSubscription {
                listeners.add(listener)
                return NvTransport.EventSubscription { listeners.remove(listener) }
            }
        }

        val client = AppSceneClient(transport)
        assertTrue(client.capabilities().supportsMultiSurface)

        val lifeA = async { client.surfaceLifecycle.take(2).toList() }
        val lifeB = async { client.surfaceLifecycle.take(1).toList() }
        val boundsJob = async { client.surfaceBoundsChanged.take(1).toList() }
        val stateJob = async { client.surfaceStateChanged.take(1).toList() }
        val dispJob = async { client.displaysChanged.take(1).toList() }
        val presJob = async { client.presenceChanged.take(1).toList() }

        while (listeners.size < 6) delay(5)

        // Malformed payload is ignored safely.
        listeners.forEach { it.onEvent(AppSceneDirectConstants.EVENT_SURFACE_LIFECYCLE, 0, byteArrayOf(0x7F)) }

        fun emit(eventId: Int, block: (WireCodec.Writer) -> Unit) {
            val w = WireCodec.Writer()
            block(w)
            val bytes = w.toByteArray()
            listeners.forEach { it.onEvent(eventId, 0, bytes) }
        }

        emit(AppSceneDirectConstants.EVENT_SURFACE_LIFECYCLE) {
            it.putU32(42); it.putU8(SurfaceLifecycleKind.Opened.rawValue)
        }
        emit(AppSceneDirectConstants.EVENT_SURFACE_BOUNDS_CHANGED) {
            SurfaceBoundsUpdate(42, 10f, 20f, 640f, 480f, 2f).encodeWire(it)
        }
        emit(AppSceneDirectConstants.EVENT_SURFACE_STATE_CHANGED) {
            it.putU32(42); it.putU8(SceneState.Maximized.rawValue)
        }
        emit(AppSceneDirectConstants.EVENT_DISPLAYS_CHANGED) {
            it.putU32(1)
            DisplayInfo(displayId = 1, boundsWidth = 1920f, boundsHeight = 1080f, isPrimary = true).encodeWire(it)
        }
        emit(AppSceneDirectConstants.EVENT_PRESENCE_CHANGED) {
            it.putU8(AppPresence.Accessory.rawValue)
        }
        emit(AppSceneDirectConstants.EVENT_SURFACE_LIFECYCLE) {
            it.putU32(42); it.putU8(SurfaceLifecycleKind.Closed.rawValue)
        }

        assertEquals(listOf(SurfaceLifecycleKind.Opened, SurfaceLifecycleKind.Closed), lifeA.await().map { it.kind })
        assertEquals(listOf(SurfaceLifecycleKind.Opened), lifeB.await().map { it.kind })
        assertEquals(640f, boundsJob.await().single().update.width)
        assertEquals(SceneState.Maximized, stateJob.await().single().state)
        assertEquals(1, dispJob.await().single().displays.size)
        assertEquals(AppPresence.Accessory, presJob.await().single().presence)
        assertEquals(0, listeners.size)
    }
}
