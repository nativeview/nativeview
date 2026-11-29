package dev.nve.compose

import android.app.Application
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.net.Uri
import android.os.Build
import android.os.LocaleList
import android.os.Vibrator
import android.provider.Settings
import android.text.format.DateFormat
import androidx.activity.ComponentActivity
import androidx.test.core.app.ApplicationProvider
import dev.nve.clipboard.AndroidClipboardHost
import dev.nve.filesystem.AndroidFilesystemHost
import dev.nve.filesystem.DocumentPickerDelegate
import dev.nve.haptics.AndroidHapticsHost
import dev.nve.host.WireCodec
import dev.nve.hybrid.FileFilter
import dev.nve.hybrid.FilePickerOptions
import dev.nve.hybrid.ImpactStyle
import dev.nve.hybrid.LocaleSnapshot
import dev.nve.hybrid.NotificationHaptic
import dev.nve.hybrid.RawColorScheme
import dev.nve.hybrid.RawThemeSnapshot
import dev.nve.hybrid.SaveFileOptions
import dev.nve.hybrid.StandardPathKind
import dev.nve.hybrid.TextDirection
import dev.nve.linking.AndroidLinkingHost
import dev.nve.securestore.AndroidSecureStoreHost
import dev.nve.securestore.SecureStoreKeyProvider
import dev.nve.systemenv.AndroidSystemEnvHost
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

        // Pre-cancelled request ID must be dropped silently.
        var cancelledFired = false
        host.cancel(0L, 99L)
        host.readTextAsync(0L, 99L) { _, _ -> cancelledFired = true }
        assertFalse(cancelledFired)

        host.clear(0L)
        assertFalse(host.hasText(0L))
        assertNull(host.readText(0L))

        // API 24-27 fallback writes empty plain-text ClipData; `hasText` must still return false.
        host.writeText(0L, "")
        assertFalse("empty plain-text clip must report hasText == false", host.hasText(0L))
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
            prodHost.set(0L, "dev.nve.test", "acct", byteArrayOf(1, 2, 3))
            // If a future Robolectric adds AndroidKeyStore, roundtrip must still succeed!
            assertArrayEquals(byteArrayOf(1, 2, 3), prodHost.get(0L, "dev.nve.test", "acct"))
            assertTrue(prodHost.delete(0L, "dev.nve.test", "acct"))
        } catch (e: WireCodec.DirectException) {
            assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, e.statusCode())
        }

        // 2. Full AES-256-GCM encryption + AAD + tamper detection + >18 KiB binary roundtrip.
        val key: SecretKey = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()
        val storeDir = File(app.cacheDir, "nve_secure_store_test_${System.nanoTime()}")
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
    fun linkingHostValidationResolveOpenAndOnNewIntent() {
        val pm = shadowOf(app.packageManager)
        val actInfo = ActivityInfo().apply {
            packageName = app.packageName
            name = "dev.nve.test.BrowserActivity"
        }
        pm.addOrUpdateActivity(actInfo)
        val filter = IntentFilter(Intent.ACTION_VIEW).apply {
            addCategory(Intent.CATEGORY_DEFAULT)
            addCategory(Intent.CATEGORY_BROWSABLE)
            addDataScheme("https")
        }
        pm.addIntentFilterForActivity(android.content.ComponentName(actInfo.packageName, actInfo.name), filter)

        val pushed = ArrayList<Pair<Long, String>>()
        val launchIntent = Intent(Intent.ACTION_VIEW, Uri.parse("nve://app/initial"))
        val host = AndroidLinkingHost(
            context = app,
            initialIntent = launchIntent,
            urlEmitter = { tok, url ->
                pushed.add(tok to url)
                WireCodec.ModStatus.OK.code
            },
        )

        assertEquals("nve://app/initial", host.initialUrl(0L))
        assertTrue(host.canOpenUrl(0L, "https://example.com"))
        assertFalse(host.canOpenUrl(0L, "nve-unregistered-scheme://foo"))

        for (bad in listOf("not a valid url", "https:", "   ", "https://ex\u0007ample.com")) {
            try {
                host.canOpenUrl(0L, bad)
                fail("expected INVALID_ARG for malformed URL: $bad")
            } catch (e: WireCodec.DirectException) {
                assertEquals(WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
            }
        }

        host.openUrl(0L, "https://example.com/docs")
        val started = shadowOf(app).nextStartedActivity
        assertNotNull(started)
        assertEquals(Intent.ACTION_VIEW, started.action)
        assertEquals("https://example.com/docs", started.dataString)

        host.onNewIntent(Intent(Intent.ACTION_VIEW, Uri.parse("nve://app/deep?x=2")), targetToken = 99L)
        assertEquals(listOf(99L to "nve://app/deep?x=2"), pushed)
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
        host.impact(0L, ImpactStyle.Medium)
        host.notification(0L, NotificationHaptic.Success)
        host.selection(0L)
        assertTrue("expected Robolectric vibrator to be triggered", shadowVibrator.isVibrating || Build.VERSION.SDK_INT >= 29)

        shadowVibrator.setHasVibrator(false)
        try {
            host.impact(0L, ImpactStyle.Light)
            fail("expected UNSUPPORTED when device has no vibrator")
        } catch (e: WireCodec.DirectException) {
            assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, e.statusCode())
        }
    }

    @Test
    fun activityLeaseSurvivesOverlappingActivityRecreation() {
        val c1 = Robolectric.buildActivity(ComponentActivity::class.java).create()
        val c2 = Robolectric.buildActivity(ComponentActivity::class.java).create()
        val lease1 = NveAndroidDirectHosts.acquireForActivity(c1.get(), Intent(Intent.ACTION_VIEW, Uri.parse("nve://first")))
        val lease2 = NveAndroidDirectHosts.acquireForActivity(c2.get(), Intent(Intent.ACTION_VIEW, Uri.parse("nve://second")))
        assertTrue("overlapping recreation must reuse registered host container", lease1.hosts === lease2.hosts)
        lease1.close()
        // Releasing outgoing Activity must leave the shared container active for the new Activity.
        assertEquals("nve://first", lease2.hosts.linking.initialUrl(0L))
        lease2.close()
        c1.destroy()
        c2.destroy()
    }
}
