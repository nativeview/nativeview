package io.github.nativeview.webview

import android.net.Uri
import android.os.Looper
import android.view.View
import android.webkit.ValueCallback
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.widget.FrameLayout
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.android.TestScene
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.NvWebviewPolicy
import io.github.nativeview.hybrid.WebViewConfig
import io.github.nativeview.webview.generated.NvWebviewTables
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import java.nio.ByteBuffer
import java.util.concurrent.atomic.AtomicReference

/** Robolectric verification of [UrlPolicy], [AndroidWebViewHost], and [NvWebViewAndroidComponent]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class HostTest {
    private lateinit var host: AndroidWebViewHost
    private lateinit var sink: RecordingSink
    private lateinit var root: FrameLayout
    private lateinit var renderer: NvSceneRenderer
    private lateinit var component: NvWebViewAndroidComponent
    private val fakeFrameHost = object : FrameHost {
        override fun send(writer: FrameHost.EventWriter): Int = 0
        override fun dispatchesSynchronously(): Boolean = false
        override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = 0
        override fun pressHit(x: Float, y: Float): Long = 0L
        override fun resourceKind(): Key64 = Key64.ZERO
        override fun resource(id: Int): ByteBuffer? = null
    }

    private class RecordingSink : WebViewEventSink {
        val log = ArrayList<String>()
        override fun onLoadStart(surfaceToken: Long, sessionId: Int, url: String) {
            log.add("start:$surfaceToken:$sessionId:$url")
        }
        override fun onLoadEnd(
            surfaceToken: Long,
            sessionId: Int,
            url: String,
            canGoBack: Boolean,
            canGoForward: Boolean
        ) {
            log.add("end:$surfaceToken:$sessionId:$url:$canGoBack:$canGoForward")
        }
        override fun onError(surfaceToken: Long, sessionId: Int, code: Int, message: String) {
            log.add("error:$surfaceToken:$sessionId:$code:$message")
        }
        override fun onMessage(surfaceToken: Long, sessionId: Int, body: String) {
            log.add("msg:$surfaceToken:$sessionId:$body")
        }
    }

    private fun fakeRequest(url: String, mainFrame: Boolean = true): WebResourceRequest =
        object : WebResourceRequest {
            override fun getUrl(): Uri = Uri.parse(url)
            override fun isForMainFrame(): Boolean = mainFrame
            override fun isRedirect(): Boolean = false
            override fun hasGesture(): Boolean = false
            override fun getMethod(): String = "GET"
            override fun getRequestHeaders(): MutableMap<String, String> = HashMap()
        }

    private fun assertDirectError(expected: WireCodec.ModStatus, block: () -> Unit) {
        try {
            block()
            fail("expected DirectException(${expected.name})")
        } catch (e: DirectException) {
            assertEquals(expected.code, e.statusCode())
        }
    }

    @Before
    fun setUp() {
        val ctx = RuntimeEnvironment.getApplication()
        sink = RecordingSink()
        host = AndroidWebViewHost(ctx, sink)
        root = FrameLayout(ctx)
        component = NvWebViewAndroidComponent(host)
        renderer = NvSceneRenderer(ctx, root, 2f)
        renderer.registerComponent(component)
    }

    @After
    fun tearDown() {
        component.clear()
        host.close()
    }

    @Test
    fun urlPolicyMatchesRustAllowlistAndClampsUtf8MessagesCleanly() {
        assertEquals("https://nativeview.org/docs", UrlPolicy.validateUrl("  https://nativeview.org/docs"))
        assertEquals("HTTP://localhost:8080/a", UrlPolicy.validateUrl("HTTP://localhost:8080/a"))
        assertEquals("ABOUT:BLANK", UrlPolicy.validateUrl(" ABOUT:BLANK"))

        val oversized = "https://example.com/" + "a".repeat(NvWebviewPolicy.WEBVIEW_MAX_URL_BYTES)
        for (bad in listOf(
            "",
            "   ",
            oversized,
            "javascript:alert(1)",
            "JAVASCRIPT:alert(1)",
            "data:text/html,<script>alert(1)</script>",
            "file:///etc/passwd",
            "vbscript:msgbox(1)",
            "//evil.example/path",
            "https://",
            "https:///no-host",
            "https://host with space/path",
            "\thttps://example.com/",
            "https://example.com/\nfoo",
            "https://example.com/\u007f"
        )) {
            assertNull("expected rejection for: $bad", UrlPolicy.validateUrl(bad))
        }

        // UTF-8 boundary clamping never splits a 4-byte emoji (🚀 = 4 UTF-8 bytes, 2 UTF-16 chars).
        assertEquals("a🚀", UrlPolicy.clampMessageBody("a🚀b", maxBytes = 5))
        assertEquals("a", UrlPolicy.clampMessageBody("a🚀b", maxBytes = 4))

        // Outbound message validation enforces generated NvWebviewPolicy cap.
        assertDirectError(WireCodec.ModStatus.INVALID_ARG) {
            UrlPolicy.validateMessageBody("x".repeat(NvWebviewPolicy.WEBVIEW_MAX_MESSAGE_BYTES + 1))
        }

        // JSON literal escaping handles line/paragraph separators and decodeJsEvalResult unescapes strings.
        assertEquals("\"a\\nb\\u2028\"", UrlPolicy.jsonStringLiteral("a\nb\u2028"))
        assertEquals("hello\nworld", UrlPolicy.decodeJsEvalResult("\"hello\\nworld\""))
        assertEquals("42", UrlPolicy.decodeJsEvalResult("42"))
        assertEquals("undefined", UrlPolicy.decodeJsEvalResult(null))

        // data_partition validation parity with Rust policy.rs.
        assertEquals(128, NvWebviewPolicy.WEBVIEW_MAX_DATA_PARTITION_BYTES)
        assertEquals("tenant_a-1.0", UrlPolicy.validateDataPartition("tenant_a-1.0"))
        assertTrue(UrlPolicy.isValidDataPartition("a".repeat(NvWebviewPolicy.WEBVIEW_MAX_DATA_PARTITION_BYTES)))
        assertFalse(UrlPolicy.isValidDataPartition("a".repeat(NvWebviewPolicy.WEBVIEW_MAX_DATA_PARTITION_BYTES + 1)))
        for (badPart in listOf("", ".", "..", "a..b", "a/b", "a\\b", "bad id", "bad:id", "é")) {
            assertNull("expected partition rejection for: $badPart", UrlPolicy.validateDataPartition(badPart))
        }
    }

    @Test
    fun dataPartitionAndEphemeralEnforceValidationMultiProfileAndCleanup() {
        val ctx = RuntimeEnvironment.getApplication()
        val assignedProfiles = ArrayList<Pair<WebView, String>>()
        val deletedProfiles = ArrayList<String>()
        val storedProfiles = LinkedHashSet<String>(
            listOf("Default", "nv_eph_crashed-orphan-1", "nv_part_existing_0123456789abcdef")
        )
        var multiProfileSupported = true

        val fakeBinder = object : WebViewProfileBinder {
            override fun isMultiProfileSupported(): Boolean = multiProfileSupported
            override fun setProfile(webView: WebView, profileName: String) {
                assignedProfiles.add(webView to profileName)
                storedProfiles.add(profileName)
            }
            override fun deleteProfile(profileName: String) {
                deletedProfiles.add(profileName)
                storedProfiles.remove(profileName)
            }
            override fun listProfileNames(): List<String> = ArrayList(storedProfiles)
        }

        val isolatedHost = AndroidWebViewHost(ctx, sink, profileBinder = fakeBinder)
        try {
            // Startup sweeps orphaned `nv_eph_*` profiles while preserving `Default` and `nv_part_*`.
            assertEquals(listOf("nv_eph_crashed-orphan-1"), deletedProfiles)
            assertTrue(storedProfiles.contains("Default"))
            assertTrue(storedProfiles.contains("nv_part_existing_0123456789abcdef"))
            deletedProfiles.clear()

            // Invalid dataPartition rejected with INVALID_ARG even before checking MULTI_PROFILE.
            for (bad in listOf("", ".", "..", "a..b", "a/b", "bad id")) {
                assertDirectError(WireCodec.ModStatus.INVALID_ARG) {
                    isolatedHost.createSession(10L, WebViewConfig(dataPartition = bad))
                }
            }
            assertTrue(assignedProfiles.isEmpty())

            // Persistent partitions use hashed `nv_part_<lower_prefix>_<xxh64>` (case-distinct,
            // trailing-dot-safe, <= 64 chars) and are NOT deleted on closeSession.
            val expectedUpper = WebViewProfileIsolation.formatPartitionProfileName("Tenant-A")
            val expectedLower = WebViewProfileIsolation.formatPartitionProfileName("tenant-a")
            assertTrue(expectedUpper.startsWith("nv_part_tenant-a_"))
            assertTrue(expectedUpper != expectedLower)
            assertTrue(expectedUpper.length <= 64)
            assertFalse(WebViewProfileIsolation.formatPartitionProfileName("foo.").endsWith("."))

            val sidPart = isolatedHost.createSession(
                10L,
                WebViewConfig(initialUrl = "https://nativeview.org", dataPartition = "Tenant-A")
            )
            assertEquals(1, assignedProfiles.size)
            assertEquals(expectedUpper, assignedProfiles[0].second)
            isolatedHost.closeSession(10L, sidPart)
            assertTrue(deletedProfiles.isEmpty())

            // Ephemeral sessions bind random UUID `nv_eph_<uuid>` + LOAD_NO_CACHE, survive a
            // concurrent host startup sweep while active, and delete cleanly on close.
            val sidEph = isolatedHost.createSession(
                10L,
                WebViewConfig(initialUrl = "https://nativeview.org", ephemeral = true)
            )
            assertEquals(2, assignedProfiles.size)
            val ephProfile = assignedProfiles[1].second
            assertTrue("ephemeral profile should use nv_eph_ prefix: $ephProfile", ephProfile.startsWith("nv_eph_"))
            val uuidPart = ephProfile.removePrefix("nv_eph_")
            assertNotNull(java.util.UUID.fromString(uuidPart))
            assertEquals(
                android.webkit.WebSettings.LOAD_NO_CACHE,
                isolatedHost.sessionWebView(sidEph)!!.settings.cacheMode
            )

            // Startup sweep of a second host MUST NOT delete the live ephemeral profile,
            // but MUST delete any unrelated orphan.
            storedProfiles.add("nv_eph_orphan-2")
            WebViewProfileIsolation.sweepOrphanedEphemeralProfiles(fakeBinder)
            assertEquals(listOf("nv_eph_orphan-2"), deletedProfiles)
            assertTrue(storedProfiles.contains(ephProfile))
            deletedProfiles.clear()

            isolatedHost.closeSession(10L, sidEph)
            assertEquals(listOf(ephProfile), deletedProfiles)

            // When MULTI_PROFILE is unavailable, requesting isolation fails safely with UNSUPPORTED
            // (never silently falls back to the default profile), while default sessions still work.
            multiProfileSupported = false
            assertDirectError(WireCodec.ModStatus.UNSUPPORTED) {
                isolatedHost.createSession(10L, WebViewConfig(dataPartition = "tenant-b"))
            }
            assertDirectError(WireCodec.ModStatus.UNSUPPORTED) {
                isolatedHost.createSession(10L, WebViewConfig(ephemeral = true))
            }
            val sidDefault = isolatedHost.createSession(10L, WebViewConfig(initialUrl = "about:blank"))
            assertTrue(sidDefault > 0)
            isolatedHost.closeSession(10L, sidDefault)
        } finally {
            isolatedHost.close()
        }
    }

    @Test
    fun capabilitiesLifecycleNavigationAndHistoryPolicyEnforced() {
        val caps = host.capabilities(10L)
        assertTrue(caps.supported)
        assertTrue(caps.supportsEvaluateScript)
        assertTrue(caps.supportsPostMessage)
        assertTrue(caps.supportsHistoryQuery)
        assertTrue(caps.supportsLoadHtml)

        // Unsafe initial URL rejected before allocating any session.
        assertDirectError(WireCodec.ModStatus.INVALID_ARG) {
            host.createSession(10L, WebViewConfig(initialUrl = "javascript:alert(1)"))
        }
        assertEquals(0, host.sessionCount())

        val sid = host.createSession(
            10L,
            WebViewConfig(
                initialUrl = "https://nativeview.org",
                allowsBackForward = false,
                javascriptEnabled = true,
                userAgent = "NVTestUA/1.0"
            )
        )
        assertTrue(sid > 0)
        assertEquals(1, host.sessionCount())
        assertEquals("https://nativeview.org", host.currentUrl(10L, sid))

        val wv = host.sessionWebView(sid)!!
        assertEquals("NVTestUA/1.0", wv.settings.userAgentString)
        assertFalse(wv.settings.allowFileAccess)
        assertFalse(wv.settings.allowContentAccess)

        // WebViewClient navigation guard blocks unsafe schemes and permits safe HTTPS.
        val client = Shadows.shadowOf(wv).webViewClient!!
        assertTrue(client.shouldOverrideUrlLoading(wv, fakeRequest("javascript:alert(1)")))
        assertTrue(client.shouldOverrideUrlLoading(wv, fakeRequest("file:///etc/passwd")))
        assertFalse(client.shouldOverrideUrlLoading(wv, fakeRequest("https://nativeview.org/next")))

        // Navigate & loadHtml validate URLs and emit load lifecycle events.
        assertDirectError(WireCodec.ModStatus.INVALID_ARG) { host.navigate(10L, sid, "data:text/html,hi") }
        assertDirectError(WireCodec.ModStatus.INVALID_ARG) {
            host.loadHtml(10L, sid, "<p>Hi</p>", "file:///tmp/")
        }
        host.navigate(10L, sid, "https://nativeview.org/guide")
        assertEquals("https://nativeview.org/guide", host.currentUrl(10L, sid))

        client.onPageStarted(wv, "https://nativeview.org/guide", null)
        Shadows.shadowOf(wv).webChromeClient!!.onProgressChanged(wv, 55)
        var state = host.navigationState(10L, sid)
        assertTrue(state.isLoading)
        assertEquals(5500, state.progressBps)
        assertFalse(state.attached)

        client.onPageFinished(wv, "https://nativeview.org/guide")
        state = host.navigationState(10L, sid)
        assertFalse(state.isLoading)
        assertEquals(10_000, state.progressBps)

        // Back/forward denied while allowsBackForward == false, allowed once enabled.
        assertDirectError(WireCodec.ModStatus.PERMISSION_DENIED) { host.goBack(10L, sid) }
        assertDirectError(WireCodec.ModStatus.PERMISSION_DENIED) { host.goForward(10L, sid) }
        host.setAllowsBackForward(10L, sid, true)
        host.goBack(10L, sid)
        host.goForward(10L, sid)

        // Main-frame error & HTTP error emit error events; sub-frame errors are ignored.
        client.onReceivedError(wv, fakeRequest("https://nativeview.org/sub.png", mainFrame = false), null)
        client.onReceivedError(wv, fakeRequest("https://nativeview.org/guide", mainFrame = true), null)
        val http404 = WebResourceResponse("text/html", "UTF-8", 404, "Not Found", emptyMap(), null)
        client.onReceivedHttpError(wv, fakeRequest("https://nativeview.org/sub.png", mainFrame = false), http404)
        client.onReceivedHttpError(wv, fakeRequest("https://nativeview.org/missing", mainFrame = true), http404)

        assertEquals(
            listOf(
                "start:10:$sid:https://nativeview.org/guide",
                "end:10:$sid:https://nativeview.org/guide:false:false",
                "error:10:$sid:${WireCodec.ModStatus.INTERNAL_ERROR.code}:WebView navigation failed",
                "error:10:$sid:404:Not Found"
            ),
            sink.log
        )

        host.closeSession(10L, sid)
        assertEquals(0, host.sessionCount())
        assertDirectError(WireCodec.ModStatus.NOT_FOUND) { host.currentUrl(10L, sid) }
    }

    @Test
    fun postMessageEvaluateScriptCancelAndSurfaceTeardownIsolation() {
        val sidA = host.createSession(100L, WebViewConfig(javascriptEnabled = true))
        val sidB = host.createSession(200L, WebViewConfig(javascriptEnabled = false))

        // Cross-surface access rejected with NOT_FOUND.
        assertDirectError(WireCodec.ModStatus.NOT_FOUND) { host.navigate(200L, sidA, "https://nativeview.org") }
        assertDirectError(WireCodec.ModStatus.NOT_FOUND) { host.closeSession(200L, sidA) }

        // Outbound postMessage rejected when JS disabled or oversized.
        assertDirectError(WireCodec.ModStatus.PERMISSION_DENIED) { host.postMessage(200L, sidB, "hello") }
        assertDirectError(WireCodec.ModStatus.INVALID_ARG) {
            host.postMessage(100L, sidA, "z".repeat(NvWebviewPolicy.WEBVIEW_MAX_MESSAGE_BYTES + 1))
        }
        host.postMessage(100L, sidA, "hello \"nv\"")
        val lastJs = Shadows.shadowOf(host.sessionWebView(sidA)!!).lastEvaluatedJavascript
        assertEquals(
            "window.dispatchEvent(new MessageEvent('message',{data:\"hello \\\"nv\\\"\"}));",
            lastJs
        )

        // Inbound script message emits bounded body when JS enabled, ignored when JS disabled.
        host.dispatchScriptMessageForTest(sidB, "ignored")
        host.dispatchScriptMessageForTest(sidA, "ping")
        assertEquals(listOf("msg:100:$sidA:ping"), sink.log)

        // evaluateScript with JS disabled fails with PERMISSION_DENIED.
        var disabledStatus = 0
        host.evaluateScript(200L, 1L, sidB, "1 + 1") { st, _ -> disabledStatus = st }
        assertEquals(WireCodec.ModStatus.PERMISSION_DENIED.code, disabledStatus)

        // Pre-cancelled requestId completes immediately with CANCELLED.
        host.cancel(100L, 42L)
        var preCancelStatus = 0
        host.evaluateScript(100L, 42L, sidA, "1 + 1") { st, _ -> preCancelStatus = st }
        assertEquals(WireCodec.ModStatus.CANCELLED.code, preCancelStatus)

        // In-flight evaluateScript cancelled when owning surface tears down; other surface stays intact.
        var teardownEvalStatus = 0
        host.evaluateScript(100L, 43L, sidA, "2 + 2") { st, _ -> teardownEvalStatus = st }
        host.onSurfaceTeardown(100L)
        assertEquals(WireCodec.ModStatus.CANCELLED.code, teardownEvalStatus)
        assertEquals(1, host.sessionCount())
        assertDirectError(WireCodec.ModStatus.NOT_FOUND) { host.currentUrl(100L, sidA) }
        assertEquals("", host.currentUrl(200L, sidB))
    }

    @Test
    fun evaluateScriptDecodesJsStringResultAndHonorsMidFlightCancel() {
        val ctx = RuntimeEnvironment.getApplication()
        val deferred = ArrayList<Pair<String, ValueCallback<String>?>>()
        val customHost = AndroidWebViewHost(ctx, sink) { c ->
            object : WebView(c) {
                override fun evaluateJavascript(script: String, resultCallback: ValueCallback<String>?) {
                    deferred.add(script to resultCallback)
                }
            }
        }
        try {
            val sid = customHost.createSession(7L, WebViewConfig(javascriptEnabled = true))

            var okStatus = -999
            var okResult: String? = null
            customHost.evaluateScript(7L, 10L, sid, "'hello\\nworld'") { st, res ->
                okStatus = st
                okResult = res
            }
            assertEquals(1, deferred.size)
            deferred[0].second!!.onReceiveValue("\"hello\\nworld\"")
            assertEquals(WireCodec.ModStatus.OK.code, okStatus)
            assertEquals("hello\nworld", okResult)

            // Mid-flight cancel invokes callback once with CANCELLED; late WebView callback is ignored.
            var cancelCalls = 0
            var cancelStatus = 0
            customHost.evaluateScript(7L, 11L, sid, "slow()") { st, _ ->
                cancelCalls++
                cancelStatus = st
            }
            customHost.cancel(7L, 11L)
            deferred[1].second!!.onReceiveValue("\"too-late\"")
            assertEquals(1, cancelCalls)
            assertEquals(WireCodec.ModStatus.CANCELLED.code, cancelStatus)
        } finally {
            customHost.close()
        }
    }

    @Test
    fun androidComponentMountsSyncsRebindsAndPreservesHostSessionsOnUnmount() {
        val sid1 = host.createSession(1L, WebViewConfig(initialUrl = "https://nativeview.org/one", javascriptEnabled = true))
        val sid2 = host.createSession(1L, WebViewConfig(initialUrl = "https://nativeview.org/two", javascriptEnabled = true))

        fun scene(frameId: Long, sessionId: Int, scrollable: Boolean, initialUrl: String = ""): TestScene {
            val s = TestScene(frameId = frameId, epoch = 1).node(2, 1, 0f, 0f, 320f, 240f)
            val t = s.table(NvWebviewTables.WebView.KEY, NvWebviewTables.WebView.WORDS)
            s.primary(2, 0)
                .set(t, 2, NvWebviewTables.WebView.SESSION_ID, sessionId)
                .set(t, 2, NvWebviewTables.WebView.SCROLLABLE, if (scrollable) 1 else 0)
                .set(t, 2, NvWebviewTables.WebView.INITIAL_URL, initialUrl)
            return s
        }

        // 1. Mount host-owned session 1 with scrollable=false.
        val f1 = scene(1L, sid1, scrollable = false)
        renderer.apply(f1.reader(), fakeFrameHost)
        val container = renderer.viewOf(f1.id(2)) as FrameLayout
        assertEquals(1, component.liveViews())
        assertSame(host.sessionWebView(sid1), container.getChildAt(0))
        assertTrue(host.navigationState(1L, sid1).attached)
        assertEquals(View.OVER_SCROLL_NEVER, host.sessionWebView(sid1)!!.overScrollMode)

        // 2. Sync scrollable=true in place.
        renderer.apply(scene(2L, sid1, scrollable = true).reader(), fakeFrameHost)
        assertEquals(View.OVER_SCROLL_IF_CONTENT_SCROLLS, host.sessionWebView(sid1)!!.overScrollMode)

        // 3. Rebind from session 1 -> session 2 without destroying session 1.
        renderer.apply(scene(3L, sid2, scrollable = true).reader(), fakeFrameHost)
        assertFalse(host.navigationState(1L, sid1).attached)
        assertTrue(host.navigationState(1L, sid2).attached)
        assertSame(host.sessionWebView(sid2), container.getChildAt(0))

        // 4. Switch to unmanaged bootstrap (`session_id = 0`, safe `initial_url`).
        renderer.apply(scene(4L, 0, scrollable = true, initialUrl = "https://nativeview.org/boot").reader(), fakeFrameHost)
        assertFalse(host.navigationState(1L, sid2).attached)
        assertEquals(3, host.sessionCount())
        assertNotNull(container.getChildAt(0) as? WebView)

        // 5. Unmount removes bootstrap session while preserving host-owned sid1 & sid2.
        renderer.apply(TestScene(frameId = 5L, epoch = 1).also { it.removed.add(it.id(2)) }.reader(), fakeFrameHost)
        assertEquals(0, component.liveViews())
        assertEquals(2, host.sessionCount())
        assertEquals("https://nativeview.org/one", host.currentUrl(1L, sid1))
        assertEquals("https://nativeview.org/two", host.currentUrl(1L, sid2))
    }

    @Test
    fun jsBridgePostMessageMarshalsFromBackgroundThreadToMainThreadAndChecksLiveness() {
        val deliveryThread = AtomicReference<Thread?>()
        val delivered = ArrayList<String>()
        host.setEventSink(object : WebViewEventSink {
            override fun onLoadStart(surfaceToken: Long, sessionId: Int, url: String) {}
            override fun onLoadEnd(
                surfaceToken: Long,
                sessionId: Int,
                url: String,
                canGoBack: Boolean,
                canGoForward: Boolean
            ) {}
            override fun onError(surfaceToken: Long, sessionId: Int, code: Int, message: String) {}
            override fun onMessage(surfaceToken: Long, sessionId: Int, body: String) {
                deliveryThread.set(Thread.currentThread())
                delivered.add("$surfaceToken:$sessionId:$body")
            }
        })

        val sid = host.createSession(55L, WebViewConfig(javascriptEnabled = true))
        val invokeBridge = host.captureJsBridgeForTest(sid)!!

        val workerError = AtomicReference<Throwable?>()
        val worker = Thread({
            try {
                invokeBridge("from-java-bridge-thread")
            } catch (t: Throwable) {
                workerError.set(t)
            }
        }, "JavaBridge-Test")
        worker.start()
        worker.join(5_000)
        assertNull(workerError.get())
        // Must not deliver synchronously on the background thread.
        assertTrue(delivered.isEmpty())

        Shadows.shadowOf(Looper.getMainLooper()).idle()
        assertEquals(listOf("55:$sid:from-java-bridge-thread"), delivered)
        assertSame(Looper.getMainLooper().thread, deliveryThread.get())

        // Queued message from a background thread must be dropped if session closes before main looper drains.
        delivered.clear()
        val worker2 = Thread({ invokeBridge("after-close") }, "JavaBridge-Close-Test")
        worker2.start()
        worker2.join(5_000)
        host.closeSession(55L, sid)
        Shadows.shadowOf(Looper.getMainLooper()).idle()
        assertTrue(delivered.isEmpty())
    }
}
