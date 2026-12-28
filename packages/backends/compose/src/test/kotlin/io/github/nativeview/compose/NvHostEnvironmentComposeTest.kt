package io.github.nativeview.compose

import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.WindowEvents
import io.github.nativeview.host.generated.NvAbi
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

/** [NvSurfaceController] reports the Compose toolkit and its registry's table keys to the runtime. */
class NvHostEnvironmentComposeTest {
    private class Leaf(override val tableKey: Key64) : NvComposePaintComponent {
        override fun createPainter(): NvComposeComponentPainter = error("never drawn")

        override fun capture(
            scene: SceneReader,
            table: TableReader,
            nodeIndex: Int,
            resources: NvResourceLookup,
            prev: NvComponentSnapshot?,
            reusable: (Int) -> Boolean,
        ): NvComponentSnapshot? = null
    }

    private val select = Key64.of("nv.select")
    private val segmented = Key64.of("nv.segmented_control")
    private val toggle = Key64.of("nv.toggle")

    private fun FakeRuntimeHost.environments(): List<ByteArray> = hostPushEvents
        .filter { it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_HOST_ENVIRONMENT }
        .map { it.third!! }

    private fun expected(vararg keys: Key64): ByteArray =
        WindowEvents.encodeHostEnvironment(
            NvAbi.HOST_TOOLKIT_ANDROID_COMPOSE,
            LongArray(keys.size + 1) { idx ->
                if (idx < keys.size) keys[idx].value() else NvAbi.HOST_CAP_NATIVE_ZOOM_TRANSITION.value()
            },
        )

    @Test
    fun reportsRegisteredTablesAtSessionStartAndOnEveryNewKey() {
        val host = FakeRuntimeHost(TestScene())
        val registry = NvComposeComponentRegistry().register(Leaf(select)).register(Leaf(segmented))
        val controller = NvSurfaceController(host, registry)
        assertEquals(1, host.environments().size, "one report at session start")
        assertArrayEquals(expected(select, segmented), host.environments()[0])

        registry.register(Leaf(toggle))
        assertEquals(2, host.environments().size, "a new key is reported")
        assertArrayEquals(expected(select, segmented, toggle), host.environments()[1])

        registry.register(Leaf(select))
        assertEquals(2, host.environments().size, "re-registering a key keeps the set")

        controller.close()
        registry.register(Leaf(Key64.of("nv.slider")))
        assertEquals(2, host.environments().size, "a closed controller stops reporting")
    }

    @Test
    fun emptyRegistryReportsTheToolkitWithoutTables() {
        val host = FakeRuntimeHost(TestScene())
        NvSurfaceController(host).use {
            assertEquals(1, host.environments().size)
            assertArrayEquals(expected(), host.environments()[0])
        }
    }

    @Test
    fun sharedRegistryReportsToEveryLiveController() {
        val registry = NvComposeComponentRegistry().register(Leaf(select))
        val first = FakeRuntimeHost(TestScene())
        val second = FakeRuntimeHost(TestScene())
        val a = NvSurfaceController(first, registry)
        NvSurfaceController(second, registry).use {
            registry.register(Leaf(toggle))
            assertArrayEquals(expected(select, toggle), first.environments().last())
            assertArrayEquals(expected(select, toggle), second.environments().last())
        }
        a.close()
    }

    @Test
    fun forwardsDisplayCornersPushEventsToRuntimeHost() {
        val host = FakeRuntimeHost(TestScene())
        NvSurfaceController(host).use { controller ->
            val publisher = WindowEvents.InsetsPublisher { service, event, payload ->
                controller.pushHostEvent(service, event, payload.copyOf())
            }
            publisher.displayCorners(44f, 44f, 32f, 32f, false)
            publisher.displayCorners(44f, 44f, 32f, 32f, false) // deduplicated

            // Split-screen top-half and freeform/floating zero transitions each emit once.
            val raw = floatArrayOf(44f, 42f, 32f, 30f)
            val masked = FloatArray(4)
            WindowEvents.maskDisplayCornersForSurface(raw, 400f, 800f, 0f, 0f, 400f, 400f, masked)
            publisher.displayCorners(masked[0], masked[1], masked[2], masked[3], false)
            WindowEvents.maskDisplayCornersForSurface(raw, 400f, 800f, 24f, 48f, 352f, 600f, masked)
            publisher.displayCorners(masked[0], masked[1], masked[2], masked[3], false)
            publisher.displayCorners(0f, 0f, 0f, 0f, false) // deduplicated against floating zero

            val pushes = host.hostPushEvents.filter {
                it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_DISPLAY_CORNERS
            }
            assertEquals(3, pushes.size)
            assertArrayEquals(WindowEvents.encodeDisplayCorners(44f, 44f, 32f, 32f, false), pushes[0].third)
            assertArrayEquals(WindowEvents.encodeDisplayCorners(44f, 42f, 0f, 0f, false), pushes[1].third)
            assertArrayEquals(WindowEvents.encodeDisplayCorners(0f, 0f, 0f, 0f, false), pushes[2].third)

            // Isolated DisplayCornersReader handles null insets cleanly without API 31 class loads.
            val outPx = floatArrayOf(9f, 9f, 9f, 9f)
            io.github.nativeview.android.internal.NvDisplayCornersReader.readRoundedCornersPx(null, outPx)
            assertArrayEquals(floatArrayOf(0f, 0f, 0f, 0f), outPx)
        }
    }
}
