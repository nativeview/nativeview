package io.github.nativeview.securestore.showcase

import android.view.View
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.SecureStoreDirectConstants
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ShowcaseActivityTest {

    private fun click(activity: ShowcaseActivity, tag: String) {
        val view = activity.window.decorView.findViewWithTag<View>(tag)
        assertNotNull("expected view with tag '$tag'", view)
        view.performClick()
    }

    @Test
    fun setGetExistsDeleteLifecycleAndEncryptedOnDiskStorage() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        // On Robolectric JVM without AndroidKeyStore, defaults cleanly to Ephemeral AES-256-GCM.
        assertEquals(DriverMode.EPHEMERAL_AES_GCM, activity.model.driverMode)
        assertEquals(0, activity.model.entryCount())

        // Missing-key read & exists before any Set.
        click(activity, ShowcaseActivity.TAG_BTN_EXISTS)
        assertEquals(false, activity.model.lastExistsResult)
        assertNull(activity.model.lastError)

        click(activity, ShowcaseActivity.TAG_BTN_GET)
        assertNull(activity.model.lastReadBytes)
        assertTrue(activity.readbackView.text.toString().contains("<not found>"))
        assertNull(activity.model.lastError)

        // Store UTF-8 secret and verify real encrypted file on disk + UTF-8 & hex readback.
        activity.serviceInput.setText("auth.nativeview.dev")
        activity.accountInput.setText("session-main")
        activity.secretInput.setText("nv_secret_value_123")
        click(activity, ShowcaseActivity.TAG_BTN_SET)

        assertEquals(1, activity.model.entryCount())
        assertTrue(activity.entryCountView.text.toString().contains("1"))

        val encryptedFiles = activity.model.activeStoreDir
            .listFiles { f -> f.isFile && f.name.endsWith(".bin") }
            .orEmpty()
        assertEquals(1, encryptedFiles.size)
        val rawBlob = encryptedFiles[0].readBytes()
        assertEquals('N'.code.toByte(), rawBlob[0])
        assertEquals('V'.code.toByte(), rawBlob[1])
        assertEquals('S'.code.toByte(), rawBlob[2])
        assertEquals('S'.code.toByte(), rawBlob[3])
        assertFalse(
            "on-disk encrypted blob must not equal plaintext",
            rawBlob.contentEquals("nv_secret_value_123".toByteArray()),
        )

        click(activity, ShowcaseActivity.TAG_BTN_EXISTS)
        assertEquals(true, activity.model.lastExistsResult)

        click(activity, ShowcaseActivity.TAG_BTN_GET)
        assertArrayEquals("nv_secret_value_123".toByteArray(), activity.model.lastReadBytes)
        val readback = activity.readbackView.text.toString()
        assertTrue(readback.contains("nv_secret_value_123"))
        assertTrue(readback.contains("6E 76 5F"))

        // Overwrite existing key preserves entry count == 1.
        activity.secretInput.setText("nv_rotated_456")
        click(activity, ShowcaseActivity.TAG_BTN_SET)
        assertEquals(1, activity.model.entryCount())
        click(activity, ShowcaseActivity.TAG_BTN_GET)
        assertArrayEquals("nv_rotated_456".toByteArray(), activity.model.lastReadBytes)

        // Delete & double-delete semantics.
        click(activity, ShowcaseActivity.TAG_BTN_DELETE)
        assertEquals(0, activity.model.entryCount())
        assertNull(activity.model.lastReadBytes)
        assertNull(activity.model.lastError)

        click(activity, ShowcaseActivity.TAG_BTN_DELETE)
        assertTrue(activity.statusView.text.toString().contains("No entry existed"))
        assertNull(activity.model.lastError)

        controller.destroy()
    }

    @Test
    fun presetButtonsPopulateAndRoundTripUtf8AndBinaryPayloads() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        // 1. API Token preset
        click(activity, "btn_preset_api_token")
        assertEquals(SecretPreset.API_TOKEN.account, activity.accountInput.text.toString())
        click(activity, ShowcaseActivity.TAG_BTN_SET)
        click(activity, ShowcaseActivity.TAG_BTN_GET)
        assertArrayEquals(SecretPreset.API_TOKEN.payloadBytes(), activity.model.lastReadBytes)

        // 2. Refresh Token preset
        click(activity, "btn_preset_refresh_token")
        assertEquals(SecretPreset.REFRESH_TOKEN.account, activity.accountInput.text.toString())
        click(activity, ShowcaseActivity.TAG_BTN_SET)
        click(activity, ShowcaseActivity.TAG_BTN_GET)
        assertArrayEquals(SecretPreset.REFRESH_TOKEN.payloadBytes(), activity.model.lastReadBytes)

        // 3. Binary Key preset (with embedded 0x00 and high bytes)
        click(activity, "btn_preset_binary_key")
        assertEquals(SecretPreset.BINARY_KEY.account, activity.accountInput.text.toString())
        click(activity, ShowcaseActivity.TAG_BTN_SET)
        click(activity, ShowcaseActivity.TAG_BTN_GET)
        assertArrayEquals(SecretPreset.BINARY_KEY.payloadBytes(), activity.model.lastReadBytes)
        val readback = activity.readbackView.text.toString()
        assertTrue(readback.contains("<binary payload, 8 B>"))
        assertTrue(readback.contains("DE AD 00 EF 01 7F 80 FF"))

        assertEquals(3, activity.model.entryCount())

        controller.destroy()
    }

    @Test
    fun validationProbesAssertExactInvalidArgOnBothDrivers() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        // Verify all 6 probes on Ephemeral AES-256-GCM driver.
        for (probe in ValidationProbe.entries) {
            click(activity, "btn_probe_${probe.name.lowercase()}")
            assertEquals(
                "probe ${probe.label} must assert ModStatus.INVALID_ARG",
                WireCodec.ModStatus.INVALID_ARG,
                activity.model.lastProbeStatus,
            )
            assertNull("passing probe must clear lastError", activity.model.lastError)
        }

        // Switch to AndroidKeyStore driver: key validation must still reject with INVALID_ARG
        // before attempting Keystore access.
        click(activity, ShowcaseActivity.TAG_BTN_DRIVER_KEYSTORE)
        assertEquals(DriverMode.ANDROID_KEYSTORE, activity.model.driverMode)
        for (probe in ValidationProbe.entries) {
            click(activity, "btn_probe_${probe.name.lowercase()}")
            assertEquals(
                "probe ${probe.label} on AndroidKeyStore must assert ModStatus.INVALID_ARG",
                WireCodec.ModStatus.INVALID_ARG,
                activity.model.lastProbeStatus,
            )
        }

        controller.destroy()
    }

    @Test
    fun driverSwitchingReportsHonestUnsupportedWhenAndroidKeyStoreAbsent() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        click(activity, ShowcaseActivity.TAG_BTN_DRIVER_KEYSTORE)
        assertEquals(DriverMode.ANDROID_KEYSTORE, activity.model.driverMode)
        assertTrue(activity.driverView.text.toString().contains("AndroidKeyStore"))

        activity.serviceInput.setText("io.github.nativeview.keystore.probe")
        activity.accountInput.setText("acct")
        activity.secretInput.setText("secret")
        click(activity, ShowcaseActivity.TAG_BTN_SET)

        if (!ShowcaseModel.isAndroidKeyStoreAvailable()) {
            assertTrue(
                "expected honest UNSUPPORTED without AndroidKeyStore, got: ${activity.model.lastError}",
                activity.model.lastError.orEmpty().contains("UNSUPPORTED"),
            )
            assertEquals(0, activity.model.entryCount())
        }

        // Switching back to Ephemeral AES-256-GCM restores working encryption cleanly.
        click(activity, ShowcaseActivity.TAG_BTN_DRIVER_EPHEMERAL)
        assertEquals(DriverMode.EPHEMERAL_AES_GCM, activity.model.driverMode)
        click(activity, ShowcaseActivity.TAG_BTN_SET)
        assertNull(activity.model.lastError)
        assertEquals(1, activity.model.entryCount())

        controller.destroy()
    }

    @Test
    fun boundedLogClearAndGeneratedConstantsSanity() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        repeat(ShowcaseModel.MAX_LOG_ENTRIES + 12) { idx ->
            activity.model.checkExists(SecretPreset.DEFAULT_SERVICE, "missing-$idx")
        }
        assertEquals(ShowcaseModel.MAX_LOG_ENTRIES, activity.model.logs.size)

        click(activity, ShowcaseActivity.TAG_BTN_CLEAR_LOG)
        assertTrue(activity.model.logs.isEmpty())
        assertEquals("(log empty)", activity.logView.text.toString())

        assertEquals(0x0012, SecureStoreDirectConstants.SERVICE_ID)
        assertEquals(1, SecureStoreDirectConstants.METHOD_GET)
        assertEquals(2, SecureStoreDirectConstants.METHOD_SET)
        assertEquals(3, SecureStoreDirectConstants.METHOD_DELETE)

        controller.destroy()
    }
}
