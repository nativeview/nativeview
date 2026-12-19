package io.github.nativeview.clipboard

import androidx.startup.AppInitializer
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ClipboardClient
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class AutoRegisterTest {
    @After
    fun tearDown() {
        NvServiceRegistry.restoreDefaults()
    }

    @Test
    fun zeroArgClipboardClientWorksViaAndroidxStartupAndErrorsActionablyWhenCleared() {
        val context = ApplicationProvider.getApplicationContext<android.content.Context>()
        // Verify manifest-discovered androidx.startup initializer is wired and idempotent.
        AppInitializer.getInstance(context).initializeComponent(ClipboardInitializer::class.java)

        val client = ClipboardClient()
        client.writeText("nv-android-autoregister-ok")
        assertTrue(client.hasText())
        assertEquals("nv-android-autoregister-ok", client.readText())

        NvServiceRegistry.clear()
        val unconfigured = ClipboardClient()
        try {
            unconfigured.hasText()
            fail("Expected DirectException(UNSUPPORTED) when nothing is registered")
        } catch (e: DirectException) {
            assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, e.statusCode())
            assertTrue(
                "Expected actionable dependency hint, got: ${e.message}",
                e.message?.contains("nativeview-clipboard-android") == true,
            )
        }
    }
}
