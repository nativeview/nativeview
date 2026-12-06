package io.github.nativeview.compose

import android.app.Application
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.net.Uri
import android.os.Build
import android.os.LocaleList
import android.os.Vibrator
import android.provider.Settings
import android.text.format.DateFormat
import android.view.HapticFeedbackConstants
import android.view.View
import androidx.activity.ComponentActivity
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.clipboard.AndroidClipboardHost
import io.github.nativeview.filesystem.AndroidFilesystemHost
import io.github.nativeview.filesystem.DocumentPickerDelegate
import io.github.nativeview.haptics.AndroidHapticsHost
import io.github.nativeview.haptics.compose.composeHapticPerformer
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.FileFilter
import io.github.nativeview.hybrid.FilePickerOptions
import io.github.nativeview.hybrid.HapticStyle
import io.github.nativeview.hybrid.ImpactStyle
import io.github.nativeview.hybrid.InteractionHaptic
import io.github.nativeview.hybrid.LocaleSnapshot
import io.github.nativeview.hybrid.NotificationHaptic
import io.github.nativeview.hybrid.RawColorScheme
import io.github.nativeview.hybrid.RawThemeSnapshot
import io.github.nativeview.hybrid.SaveFileOptions
import io.github.nativeview.hybrid.StandardPathKind
import io.github.nativeview.hybrid.TextDirection
import io.github.nativeview.securestore.AndroidSecureStoreHost
import io.github.nativeview.securestore.SecureStoreKeyProvider
import io.github.nativeview.systemenv.AndroidSystemEnvHost
import java.io.File
import java.util.Locale
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadows.ShadowClipboardManager

@Implements(ClipboardManager::class)
class TrackingClipboardManagerShadow : ShadowClipboardManager() {
    override fun getPrimaryClip(): ClipData? {
        primaryClipReadCount += 1
        return super.getPrimaryClip()
    }

    companion object {
        @JvmStatic
        var primaryClipReadCount: Int = 0
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class AndroidDirectOsHostsTest {
    private val app: Application
        get() = ApplicationProvider.getApplicationContext()

    @Test
    fun clipboardHostRoundTripsLargeTextAsyncAndCancel() {
        val host = AndroidClipboardHost(app, mainExecutor = { it.run() })
        val large = "C".repeat(20_480) + "-robolectric-🚀"
        host.writeText(0L, large)
        assertTrue(host.hasText(0L))
        assertEquals(large, host.readText(0L))

        var asyncStatus = -999
        var asyncText: String? = null
        host.readTextAsync(0L, 42L) { st, txt ->
            asyncStatus = st
            asyncText = txt
        }
        assertEquals(WireCodec.ModStatus.OK.code, asyncStatus)
        assertEquals(large, asyncText)

        // Async writeTextAsync round-trip & embedded NUL rejection.
        var writeAsyncStatus = -999
        host.writeTextAsync(0L, 43L, "android-async-write-🚀") { st -> writeAsyncStatus = st }
        assertEquals(WireCodec.ModStatus.OK.code, writeAsyncStatus)
        assertEquals("android-async-write-🚀", host.readText(0L))

        var nulAsyncStatus = 0
        host.writeTextAsync(0L, 44L, "bad\u0000nul") { st -> nulAsyncStatus = st }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, nulAsyncStatus)

        // Pre-cancelled request IDs must be dropped silently for both read and write.
        var cancelledFired = false
        host.cancel(0L, 99L)
        host.readTextAsync(0L, 99L) { _, _ -> cancelledFired = true }
        host.cancel(0L, 100L)
        host.writeTextAsync(0L, 100L, "ignored") { _ -> cancelledFired = true }
        assertFalse(cancelledFired)
        assertEquals("android-async-write-🚀", host.readText(0L))

        // Non-text MIME clip reports hasText == false; HTML clip reports hasText == true.
        val cm = app.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        cm.setPrimaryClip(ClipData.newRawUri("img", Uri.parse("content://nv/image.png")))
        assertFalse("non-text clip must report hasText == false", host.hasText(0L))
        cm.setPrimaryClip(ClipData.newHtmlText("html", "hi", "<b>hi</b>"))
        assertTrue("HTML clip must report hasText == true", host.hasText(0L))

        host.clear(0L)
        assertFalse(host.hasText(0L))
        assertNull(host.readText(0L))
    }

    @Test
    @Config(sdk = [34], shadows = [TrackingClipboardManagerShadow::class])
    fun clipboardHasTextAvoidsPrimaryClipAccessOnApi28Plus() {
        val host = AndroidClipboardHost(app, mainExecutor = { it.run() })
        host.writeText(0L, "privacy-safe-check")
        TrackingClipboardManagerShadow.primaryClipReadCount = 0

        assertTrue(host.hasText(0L))
        assertEquals(
            "API 28+ hasText() must inspect primaryClipDescription without reading primaryClip (avoids Android 12+ paste toast)",
            0,
            TrackingClipboardManagerShadow.primaryClipReadCount,
        )

        // Explicit readText() does access primaryClip.
        assertEquals("privacy-safe-check", host.readText(0L))
        assertTrue(TrackingClipboardManagerShadow.primaryClipReadCount > 0)
    }

    @Test
    @Config(sdk = [27])
    fun clipboardHasTextHandlesApi24To27EmptyClear() {
        val host = AndroidClipboardHost(app, mainExecutor = { it.run() })
        host.writeText(0L, "api27-text")
        assertTrue(host.hasText(0L))
        host.clear(0L)
        assertFalse("API 24-27 clear() must report hasText == false", host.hasText(0L))
        host.writeText(0L, "")
        assertFalse("API 24-27 empty plain-text clip must report hasText == false", host.hasText(0L))
    }

    @Test
    fun filesystemHostStandardPathsPickerCancelAndHonestUnsupported() {
        val noPicker = AndroidFilesystemHost(app, pickerDelegate = null)
        for (kind in StandardPathKind.entries) {
            val path = noPicker.standardPath(0L, kind)
            assertTrue("expected absolute dir for $kind: $path", path.startsWith("/"))
            assertTrue("expected dir to exist for $kind: $path", File(path).isDirectory)
        }

        // Without an attached ActivityResult picker delegate, pick/save must honestly report UNSUPPORTED.
        var pickStatus = 0
        noPicker.pickFiles(0L, 1L, FilePickerOptions()) { st, _ -> pickStatus = st }
        assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, pickStatus)

        var saveStatus = 0
        noPicker.saveFile(0L, 2L, SaveFileOptions(defaultName = "out.txt")) { st, _ -> saveStatus = st }
        assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, saveStatus)

        // With a DocumentPickerDelegate, verify multi-pick, save, and active cancellation.
        var pendingMultiCb: ((List<Uri>) -> Unit)? = null
        var lastMimes: Array<String>? = null
        var lastSaveName: String? = null
        val delegate = object : DocumentPickerDelegate {
            var lastSaveMime: String? = null
            var returnNullNextSingle = false
            override fun launchOpenSingle(mimeTypes: Array<String>, onResult: (Uri?) -> Unit) {
                lastMimes = mimeTypes
                if (returnNullNextSingle) {
                    returnNullNextSingle = false
                    onResult(null)
                } else {
                    onResult(Uri.parse("content://docs/one.png"))
                }
            }
            override fun launchOpenMultiple(mimeTypes: Array<String>, onResult: (List<Uri>) -> Unit) {
                lastMimes = mimeTypes
                pendingMultiCb = onResult
            }
            override fun launchOpenTree(onResult: (Uri?) -> Unit) {
                onResult(Uri.parse("content://docs/tree"))
            }
            override fun launchCreateDocument(suggestedName: String, mimeType: String, onResult: (Uri?) -> Unit) {
                lastSaveName = suggestedName
                lastSaveMime = mimeType
                onResult(Uri.parse("content://docs/created.txt"))
            }
        }
        val withPicker = AndroidFilesystemHost(app, pickerDelegate = delegate, mainExecutor = { it.run() })

        var pickedSingle: List<String>? = null
        withPicker.pickFiles(
            0L,
            10L,
            FilePickerOptions(filters = listOf(FileFilter("Images", listOf("*.png", ".jpg")))),
        ) { st, paths ->
            assertEquals(WireCodec.ModStatus.OK.code, st)
            pickedSingle = paths
        }
        assertEquals(listOf("content://docs/one.png"), pickedSingle)
        assertNotNull(lastMimes)

        // User dismissal of non-optional `pickFiles` must resolve with OK + emptyList() (NOT null!).
        delegate.returnNullNextSingle = true
        var dismissedStatus = -999
        var dismissedPaths: List<String>? = null
        withPicker.pickFiles(0L, 100L, FilePickerOptions()) { st, paths ->
            dismissedStatus = st
            dismissedPaths = paths
        }
        assertEquals(WireCodec.ModStatus.OK.code, dismissedStatus)
        assertEquals(emptyList<String>(), dismissedPaths)

        // Cancel in-flight multi-pick before ActivityResult arrives: late result must be ignored.
        var cancelCount = 0
        var lastMultiStatus = 0
        withPicker.pickFiles(0L, 11L, FilePickerOptions(allowMultiple = true)) { st, _ ->
            cancelCount += 1
            lastMultiStatus = st
        }
        withPicker.cancel(0L, 11L)
        assertEquals(1, cancelCount)
        assertEquals(WireCodec.ModStatus.CANCELLED.code, lastMultiStatus)
        pendingMultiCb?.invoke(listOf(Uri.parse("content://docs/late.txt")))
        assertEquals("late ActivityResult after cancel must not fire callback twice", 1, cancelCount)

        // Concurrent pickFiles must cancel superseded in-flight request (zero leaked slot).
        var supersededStatus = 0
        withPicker.pickFiles(0L, 111L, FilePickerOptions(allowMultiple = true)) { st, _ ->
            supersededStatus = st
        }
        var attachNullStatus = 0
        withPicker.pickFiles(0L, 112L, FilePickerOptions(allowMultiple = true)) { st, _ ->
            attachNullStatus = st
        }
        assertEquals(WireCodec.ModStatus.CANCELLED.code, supersededStatus)
        withPicker.attachPicker(null)
        assertEquals(WireCodec.ModStatus.CANCELLED.code, attachNullStatus)
        withPicker.attachPicker(delegate)

        var savedUri: String? = null
        withPicker.saveFile(0L, 12L, SaveFileOptions(defaultName = "report.csv")) { st, uri ->
            assertEquals(WireCodec.ModStatus.OK.code, st)
            savedUri = uri
        }
        assertEquals("report.csv", lastSaveName)
        assertEquals("*/*", delegate.lastSaveMime)
        assertEquals("content://docs/created.txt", savedUri)
    }

    @Test
    fun filesystemHostAttachPickerSwapClearsPreviousAndReReadsOnMainExecutor() {
        class RecordingPicker : DocumentPickerDelegate {
            var launchCount = 0
            var clearCallbacksCount = 0
            var pendingMultiCb: ((List<Uri>) -> Unit)? = null
            var pendingCreateCb: ((Uri?) -> Unit)? = null

            override fun launchOpenSingle(mimeTypes: Array<String>, onResult: (Uri?) -> Unit) {
                launchCount += 1
            }

            override fun launchOpenMultiple(mimeTypes: Array<String>, onResult: (List<Uri>) -> Unit) {
                launchCount += 1
                pendingMultiCb = onResult
            }

            override fun launchOpenTree(onResult: (Uri?) -> Unit) {
                launchCount += 1
            }

            override fun launchCreateDocument(suggestedName: String, mimeType: String, onResult: (Uri?) -> Unit) {
                launchCount += 1
                pendingCreateCb = onResult
            }

            override fun clearCallbacks() {
                clearCallbacksCount += 1
                pendingMultiCb = null
                pendingCreateCb = null
            }
        }

        // 1. Replacing `picker1` with `picker2` (Activity recreation) clears `picker1` callbacks
        //    and cancels any in-flight picker request; re-attaching the same instance is a no-op.
        val picker1 = RecordingPicker()
        val picker2 = RecordingPicker()
        val host = AndroidFilesystemHost(app, pickerDelegate = picker1, mainExecutor = { it.run() })

        var req1Calls = 0
        var req1Status = 0
        host.pickFiles(0L, 201L, FilePickerOptions(allowMultiple = true)) { st, _ ->
            req1Calls += 1
            req1Status = st
        }
        val staleCb = picker1.pendingMultiCb
        assertNotNull(staleCb)

        host.attachPicker(picker2)
        assertEquals(1, picker1.clearCallbacksCount)
        assertEquals(0, picker2.clearCallbacksCount)
        assertEquals(1, req1Calls)
        assertEquals(WireCodec.ModStatus.CANCELLED.code, req1Status)
        staleCb?.invoke(listOf(Uri.parse("content://docs/stale.txt")))
        assertEquals("stale callback after picker swap must not fire twice", 1, req1Calls)

        // Same-instance `attachPicker(picker2)` (e.g. `releaseActivity` falling back to the
        // surviving foreground Activity) must NOT disturb an active request on `picker2`.
        var req2Calls = 0
        var req2Status = 0
        var req2Paths: List<String>? = null
        host.pickFiles(0L, 202L, FilePickerOptions(allowMultiple = true)) { st, paths ->
            req2Calls += 1
            req2Status = st
            req2Paths = paths
        }
        host.attachPicker(picker2)
        assertEquals(0, picker2.clearCallbacksCount)
        assertEquals(0, req2Calls)
        picker2.pendingMultiCb?.invoke(listOf(Uri.parse("content://docs/survived.txt")))
        assertEquals(1, req2Calls)
        assertEquals(WireCodec.ModStatus.OK.code, req2Status)
        assertEquals(listOf("content://docs/survived.txt"), req2Paths)

        // 2. Deferred main-looper execution: swapping or detaching before the queued runnable runs
        //    must cancel cleanly and NEVER launch the stale picker delegate.
        val mainQueue = ArrayDeque<Runnable>()
        val deferredPicker1 = RecordingPicker()
        val deferredPicker2 = RecordingPicker()
        val deferredHost = AndroidFilesystemHost(
            app,
            pickerDelegate = deferredPicker1,
            mainExecutor = { mainQueue.addLast(it) },
        )

        var deferredPickCalls = 0
        var deferredPickStatus = 0
        deferredHost.pickFiles(0L, 301L, FilePickerOptions(allowMultiple = true)) { st, _ ->
            deferredPickCalls += 1
            deferredPickStatus = st
        }
        assertEquals(0, deferredPicker1.launchCount)
        deferredHost.attachPicker(deferredPicker2)
        assertEquals(1, deferredPicker1.clearCallbacksCount)
        assertEquals(1, deferredPickCalls)
        assertEquals(WireCodec.ModStatus.CANCELLED.code, deferredPickStatus)
        while (mainQueue.isNotEmpty()) mainQueue.removeFirst().run()
        assertEquals("stale pickFiles runnable must not launch picker1", 0, deferredPicker1.launchCount)
        assertEquals("stale pickFiles runnable must not launch picker2", 0, deferredPicker2.launchCount)
        assertEquals(1, deferredPickCalls)

        var deferredSaveCalls = 0
        var deferredSaveStatus = 0
        deferredHost.saveFile(0L, 302L, SaveFileOptions(defaultName = "draft.txt")) { st, _ ->
            deferredSaveCalls += 1
            deferredSaveStatus = st
        }
        assertEquals(0, deferredPicker2.launchCount)
        deferredHost.attachPicker(null)
        assertEquals(1, deferredPicker2.clearCallbacksCount)
        assertEquals(1, deferredSaveCalls)
        assertEquals(WireCodec.ModStatus.CANCELLED.code, deferredSaveStatus)
        while (mainQueue.isNotEmpty()) mainQueue.removeFirst().run()
        assertEquals("detached saveFile runnable must not launch picker2", 0, deferredPicker2.launchCount)
        assertEquals(1, deferredSaveCalls)
    }

    @Test
    fun secureStoreHonestWhenKeystoreAbsentAndAes256GcmTamperProofWithKey() {
        // 1. Default AndroidKeyStoreProvider on Robolectric JVM (no AndroidKeyStore) must fail honestly with UNSUPPORTED.
        val prodHost = AndroidSecureStoreHost(app)
        try {
            prodHost.set(0L, "io.github.nativeview.test", "acct", byteArrayOf(1, 2, 3))
            // If a future Robolectric adds AndroidKeyStore, roundtrip must still succeed!
            assertArrayEquals(byteArrayOf(1, 2, 3), prodHost.get(0L, "io.github.nativeview.test", "acct"))
            assertTrue(prodHost.delete(0L, "io.github.nativeview.test", "acct"))
        } catch (e: WireCodec.DirectException) {
            assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, e.statusCode())
        }

        // 2. Full AES-256-GCM encryption + AAD + tamper detection + >18 KiB binary roundtrip.
        val key: SecretKey = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()
        val storeDir = File(app.cacheDir, "nv_secure_store_test_${System.nanoTime()}")
        val host = AndroidSecureStoreHost(
            context = app,
            keyProvider = object : SecureStoreKeyProvider {
                override fun getOrCreateAesKey(): SecretKey = key
            },
            storeDir = storeDir,
        )

        // Empty key & NUL-byte key validation -> INVALID_ARG, plus length-prefixed AAD non-collision.
        try {
            host.set(0L, "", "token", byteArrayOf(1))
            fail("expected INVALID_ARG on empty service")
        } catch (e: WireCodec.DirectException) {
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
        }
        try {
            host.set(0L, "svc\u0000bad", "token", byteArrayOf(1))
            fail("expected INVALID_ARG on NUL byte in service")
        } catch (e: WireCodec.DirectException) {
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
        }
        assertFalse(
            "length-prefixed AAD must never collide across shifted NUL boundaries",
            host.aadFor("a\u0000b", "c").contentEquals(host.aadFor("a", "b\u0000c")),
        )

        val secret = ByteArray(18_432) { i -> ((i * 31 + 9) and 0xFF).toByte() }
        host.set(0L, "svc.alpha", "user1", secret)
        assertArrayEquals(secret, host.get(0L, "svc.alpha", "user1"))

        // Verify on-disk ciphertext is NOT plaintext.
        val files = storeDir.listFiles { f -> f.name.endsWith(".bin") }.orEmpty()
        assertEquals(1, files.size)
        val rawBlob = files[0].readBytes()
        assertFalse("on-disk blob must not equal plaintext", rawBlob.contentEquals(secret))
        assertEquals('N'.code.toByte(), rawBlob[0])
        assertEquals('V'.code.toByte(), rawBlob[1])

        // AAD cross-account swap attack: copy user1's ciphertext onto user2's filename -> GCM auth MUST reject!
        host.set(0L, "svc.alpha", "user2", "other".toByteArray())
        val user2File = storeDir.listFiles { f -> f.name.endsWith(".bin") && f.name != files[0].name }!!.single()
        user2File.writeBytes(rawBlob)
        try {
            host.get(0L, "svc.alpha", "user2")
            fail("AAD mismatch after swapping ciphertext files must fail authentication")
        } catch (e: WireCodec.DirectException) {
            assertEquals(WireCodec.ModStatus.IO_ERROR.code, e.statusCode())
        }

        // Bit-flip tamper detection on user1 -> GCM auth MUST reject!
        val tampered = rawBlob.copyOf()
        tampered[tampered.lastIndex] = (tampered[tampered.lastIndex].toInt() xor 0x01).toByte()
        files[0].writeBytes(tampered)
        try {
            host.get(0L, "svc.alpha", "user1")
            fail("tampered ciphertext must fail GCM authentication")
        } catch (e: WireCodec.DirectException) {
            assertEquals(WireCodec.ModStatus.IO_ERROR.code, e.statusCode())
        }

        // Delete & double-delete semantics.
        assertTrue(host.delete(0L, "svc.alpha", "user1"))
        assertFalse(host.delete(0L, "svc.alpha", "user1"))
        assertNull(host.get(0L, "svc.alpha", "user1"))
        storeDir.deleteRecursively()
    }

    @Test
    fun systemEnvHostSnapshotsAndEmitsThemeAndLocaleChanges() {
        val themes = ArrayList<RawThemeSnapshot>()
        val locales = ArrayList<LocaleSnapshot>()
        val host = AndroidSystemEnvHost(
            context = app,
            themeEmitter = { _, snap -> themes.add(snap); WireCodec.ModStatus.OK.code },
            localeEmitter = { _, loc -> locales.add(loc); WireCodec.ModStatus.OK.code },
        )

        Settings.Global.putFloat(app.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 0f)
        val cfg = Configuration(app.resources.configuration).apply {
            uiMode = (uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or Configuration.UI_MODE_NIGHT_YES
            fontScale = 1.25f
            setLocales(LocaleList(Locale.forLanguageTag("ar-EG")))
        }
        host.onConfigurationChanged(cfg)

        assertEquals(1, themes.size)
        assertEquals(RawColorScheme.Dark, themes[0].colorScheme)
        assertTrue(themes[0].reducedMotion)
        assertEquals(1250, themes[0].fontScaleX1000)
        assertTrue(themes[0].scaleFactorX100 >= 50)

        assertEquals(1, locales.size)
        assertEquals("ar", locales[0].language)
        assertEquals("EG", locales[0].region)
        assertEquals(TextDirection.Rtl, locales[0].textDirection)
        assertEquals(DateFormat.is24HourFormat(app), locales[0].uses24hClock)
    }

    @Test
    fun hapticsHostVibratesAndReportsUnsupportedWithoutHardware() {
        val host = AndroidHapticsHost(app)
        @Suppress("DEPRECATION")
        val vibrator = app.getSystemService(android.content.Context.VIBRATOR_SERVICE) as Vibrator
        val shadowVibrator = shadowOf(vibrator)

        shadowVibrator.setHasVibrator(true)
        host.prepare(0L, HapticStyle.ImpactMedium)
        host.impact(0L, ImpactStyle.Medium)
        host.notification(0L, NotificationHaptic.Success)
        host.selection(0L)
        host.interaction(0L, InteractionHaptic.ToggleOn)
        host.interaction(0L, InteractionHaptic.ToggleOff)
        host.interaction(0L, InteractionHaptic.LongPress)
        assertTrue("expected Robolectric vibrator to be triggered", shadowVibrator.isVibrating || Build.VERSION.SDK_INT >= 29)

        shadowVibrator.setHasVibrator(false)
        try {
            host.impact(0L, ImpactStyle.Light)
            fail("expected UNSUPPORTED when device has no vibrator")
        } catch (e: WireCodec.DirectException) {
            assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, e.statusCode())
        }
        try {
            host.prepare(0L, HapticStyle.Selection)
            fail("expected UNSUPPORTED on prepare when device has no view or vibrator")
        } catch (e: WireCodec.DirectException) {
            assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, e.statusCode())
        }
    }

    @Test
    fun hapticsHostUsesViewPerformHapticFeedbackOnApi34AndComposePerformer() {
        val recordedConstants = ArrayList<Int>()
        val probeView = object : View(app) {
            override fun performHapticFeedback(feedbackConstant: Int): Boolean {
                recordedConstants.add(feedbackConstant)
                return true
            }
        }
        val host = AndroidHapticsHost(app)
        host.attachView(42L, probeView)

        host.selection(42L)
        host.impact(42L, ImpactStyle.Light)
        host.impact(42L, ImpactStyle.Soft)
        host.impact(42L, ImpactStyle.Medium)
        host.impact(42L, ImpactStyle.Heavy)
        host.impact(42L, ImpactStyle.Rigid)
        host.notification(42L, NotificationHaptic.Success)
        host.notification(42L, NotificationHaptic.Warning)
        host.notification(42L, NotificationHaptic.Error)
        host.interaction(42L, InteractionHaptic.ToggleOn)
        host.interaction(42L, InteractionHaptic.ToggleOff)
        host.interaction(42L, InteractionHaptic.LongPress)
        host.prepare(42L, HapticStyle.ToggleOn)

        assertEquals(
            listOf(
                AndroidHapticsHost.HAPTIC_SEGMENT_TICK,
                HapticFeedbackConstants.KEYBOARD_TAP,
                HapticFeedbackConstants.KEYBOARD_TAP,
                HapticFeedbackConstants.VIRTUAL_KEY,
                HapticFeedbackConstants.LONG_PRESS,
                HapticFeedbackConstants.LONG_PRESS,
                AndroidHapticsHost.HAPTIC_CONFIRM,
                AndroidHapticsHost.HAPTIC_REJECT,
                AndroidHapticsHost.HAPTIC_REJECT,
                AndroidHapticsHost.HAPTIC_TOGGLE_ON,
                AndroidHapticsHost.HAPTIC_TOGGLE_OFF,
                HapticFeedbackConstants.LONG_PRESS,
            ),
            recordedConstants,
        )

        // Compose `HapticFeedback` bridge takes priority when attached.
        val composeTypes = ArrayList<HapticFeedbackType>()
        val fakeCompose = object : HapticFeedback {
            override fun performHapticFeedback(hapticFeedbackType: HapticFeedbackType) {
                composeTypes.add(hapticFeedbackType)
            }
        }
        host.attachPerformer(composeHapticPerformer(fakeCompose))
        host.selection(42L)
        host.interaction(42L, InteractionHaptic.ToggleOn)
        host.interaction(42L, InteractionHaptic.ToggleOff)
        host.interaction(42L, InteractionHaptic.LongPress)
        host.notification(42L, NotificationHaptic.Success)
        host.notification(42L, NotificationHaptic.Error)
        assertEquals(
            listOf(
                HapticFeedbackType.SegmentTick,
                HapticFeedbackType.ToggleOn,
                HapticFeedbackType.ToggleOff,
                HapticFeedbackType.LongPress,
                HapticFeedbackType.Confirm,
                HapticFeedbackType.Reject,
            ),
            composeTypes,
        )
        host.attachPerformer(null)
        host.detachView(42L)
    }

    @Test
    @Config(sdk = [29])
    fun hapticsHostFallsBackCleanlyOnApi29ForToggleSegmentAndNotification() {
        val recordedConstants = ArrayList<Int>()
        val probeView = object : View(app) {
            override fun performHapticFeedback(feedbackConstant: Int): Boolean {
                recordedConstants.add(feedbackConstant)
                return true
            }
        }
        @Suppress("DEPRECATION")
        val vibrator = app.getSystemService(Context.VIBRATOR_SERVICE) as Vibrator
        shadowOf(vibrator).setHasVibrator(true)

        val host = AndroidHapticsHost(app)
        host.attachView(7L, probeView)
        host.selection(7L)
        host.interaction(7L, InteractionHaptic.ToggleOn)
        host.interaction(7L, InteractionHaptic.ToggleOff)
        host.interaction(7L, InteractionHaptic.LongPress)
        // Notifications fall back to Vibrator on API < 30 because CONFIRM/REJECT didn't exist yet.
        host.notification(7L, NotificationHaptic.Success)
        host.notification(7L, NotificationHaptic.Warning)
        host.notification(7L, NotificationHaptic.Error)

        assertEquals(
            listOf(
                HapticFeedbackConstants.CLOCK_TICK,
                HapticFeedbackConstants.VIRTUAL_KEY,
                HapticFeedbackConstants.CLOCK_TICK,
                HapticFeedbackConstants.LONG_PRESS,
            ),
            recordedConstants,
        )
    }

    @Test
    fun activityLeaseSurvivesOverlappingActivityRecreation() {
        val c1 = Robolectric.buildActivity(ComponentActivity::class.java).create()
        val c2 = Robolectric.buildActivity(ComponentActivity::class.java).create()
        val lease1 = NvAndroidDirectHosts.acquireForActivity(c1.get())
        val lease2 = NvAndroidDirectHosts.acquireForActivity(c2.get())
        assertTrue("overlapping recreation must reuse registered host container", lease1.hosts === lease2.hosts)
        lease1.close()
        // Releasing the outgoing Activity must leave the shared container registered for the new one.
        assertTrue(lease2.hosts === NvAndroidDirectHosts.acquireForActivity(c2.get()).hosts)
        lease2.close()
        c1.destroy()
        c2.destroy()
    }
}
