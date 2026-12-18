package io.github.nativeview.android

import io.github.nativeview.host.Key64
import io.github.nativeview.host.WindowEvents
import io.github.nativeview.host.generated.NvAbi
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** [NvAndroidViewSurface] reports the Android Views toolkit and its registered table keys to the runtime. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class HostEnvironmentReportTest {
    private class Leaf(private val key: Key64) : NvAndroidComponent {
        override fun tableKey(): Key64 = key
        override fun clear() {}
    }

    private val select = Key64.of("nv.select")
    private val segmented = Key64.of("nv.segmented_control")

    private fun FakeSurfaceBackend.environments(): List<ByteArray> = hostEvents
        .filter { it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_HOST_ENVIRONMENT }
        .map { it.third!! }

    private fun expected(vararg keys: Key64): ByteArray =
        WindowEvents.encodeHostEnvironment(
            NvAbi.HOST_TOOLKIT_ANDROID_VIEWS,
            LongArray(keys.size + 1) { idx ->
                if (idx < keys.size) keys[idx].value() else NvAbi.HOST_CAP_NATIVE_ZOOM_TRANSITION.value()
            },
        )

    @Test
    fun reportsAtSessionStartAndAfterEveryNewComponent() {
        val backend = FakeSurfaceBackend()
        val surface = NvAndroidViewSurface(RuntimeEnvironment.getApplication(), 3, backend)
        assertEquals("one report at session start", 1, backend.environments().size)
        assertArrayEquals(expected(), backend.environments()[0])

        surface.registerComponent(Leaf(select))
        surface.registerComponent(Leaf(segmented))
        assertEquals(3, backend.environments().size)
        assertArrayEquals(expected(select), backend.environments()[1])
        assertArrayEquals(expected(select, segmented), backend.environments()[2])

        surface.registerComponent(Leaf(select))
        assertEquals("re-registering a key keeps the set", 3, backend.environments().size)

        surface.destroy()
        surface.registerComponent(Leaf(Key64.of("nv.slider")))
        assertEquals("a destroyed surface stops reporting", 3, backend.environments().size)
    }

    @Test
    fun registryListsKeysInRegistrationOrder() {
        val registry = NvAndroidComponentRegistry().register(Leaf(segmented)).register(Leaf(select)).register(Leaf(segmented))
        assertArrayEquals(longArrayOf(segmented.value(), select.value()), registry.tableKeys())
    }
}
