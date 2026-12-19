package io.github.nativeview.systemenv

import android.content.res.Configuration
import androidx.startup.AppInitializer
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.RawColorScheme
import io.github.nativeview.hybrid.SystemEnvClient
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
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
    fun zeroArgSystemEnvClientWorksWithEventsAndErrorsActionablyWhenCleared() = runBlocking {
        val context = ApplicationProvider.getApplicationContext<android.app.Application>()
        AppInitializer.getInstance(context).initializeComponent(SystemEnvInitializer::class.java)

        val client = SystemEnvClient()
        val theme = client.getTheme()
        val locale = client.getLocale()
        assertTrue(theme.scaleFactorX100 >= 50)
        assertTrue(locale.tag.isNotEmpty())

        // Retained initial theme event + live configuration change event.
        val firstReceived = CompletableDeferred<Unit>()
        val collected = async {
            withTimeout(5_000) {
                client.themeChanged.onEach { firstReceived.complete(Unit) }.take(2).toList()
            }
        }
        withTimeout(5_000) { firstReceived.await() }
        val darkConfig = Configuration(context.resources.configuration).apply {
            uiMode = (uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or Configuration.UI_MODE_NIGHT_YES
        }
        context.onConfigurationChanged(darkConfig)
        val events = collected.await()
        assertEquals(2, events.size)
        assertEquals(RawColorScheme.Dark, events.last().snapshot.colorScheme)

        // When nothing is registered, both methods and event flows throw UNSUPPORTED (-2).
        NvServiceRegistry.clear()
        val unconfigured = SystemEnvClient()
        try {
            unconfigured.getTheme()
            fail("Expected DirectException(UNSUPPORTED) on unconfigured getTheme()")
        } catch (e: DirectException) {
            assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, e.statusCode())
            assertTrue(e.message?.contains("nativeview-system-env-android") == true)
        }
        try {
            unconfigured.themeChanged.first()
            fail("Expected DirectException(UNSUPPORTED) on unconfigured themeChanged flow")
        } catch (e: DirectException) {
            assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, e.statusCode())
            assertTrue(e.message?.contains("nativeview-system-env-android") == true)
        }
    }
}
