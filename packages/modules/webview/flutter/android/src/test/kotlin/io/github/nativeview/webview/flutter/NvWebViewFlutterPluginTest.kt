package io.github.nativeview.webview.flutter

import android.app.Activity
import android.content.Context
import android.net.Uri
import android.webkit.ValueCallback
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.widget.FrameLayout
import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.flutter.embedding.engine.plugins.activity.ActivityPluginBinding
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.flutter.plugin.common.StandardMethodCodec
import io.flutter.plugin.platform.PlatformViewFactory
import io.flutter.plugin.platform.PlatformViewRegistry
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NvWebviewPolicy
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.lang.reflect.Proxy
import java.nio.ByteBuffer
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

private class RecordingBinaryMessenger : BinaryMessenger {
    val outgoingCalls = ArrayList<MethodCall>()
    private val handlers = HashMap<String, BinaryMessenger.BinaryMessageHandler>()

    override fun send(channel: String, message: ByteBuffer?) {
        send(channel, message, null)
    }

    override fun send(channel: String, message: ByteBuffer?, callback: BinaryMessenger.BinaryReply?) {
        if (message != null) {
            message.rewind()
            outgoingCalls.add(StandardMethodCodec.INSTANCE.decodeMethodCall(message))
        }
        callback?.reply(null)
    }

    override fun setMessageHandler(channel: String, handler: BinaryMessenger.BinaryMessageHandler?) {
        if (handler == null) handlers.remove(channel) else handlers[channel] = handler
    }
}

private class RecordingPlatformViewRegistry : PlatformViewRegistry {
    val factories = HashMap<String, PlatformViewFactory>()

    override fun registerViewFactory(viewTypeId: String, factory: PlatformViewFactory): Boolean {
        factories[viewTypeId] = factory
        return true
    }
}

private class RecordingResult : MethodChannel.Result {
    var successCount = 0
    var errorCount = 0
    var successCalled = false
    var successValue: Any? = null
    var errorCode: String? = null
    var errorMessage: String? = null
    var notImplementedCalled = false

    override fun success(result: Any?) {
        successCount++
        successCalled = true
        successValue = result
    }

    override fun error(errorCode: String, errorMessage: String?, errorDetails: Any?) {
        errorCount++
        this.errorCode = errorCode
        this.errorMessage = errorMessage
    }

    override fun notImplemented() {
        notImplementedCalled = true
    }
}

private class CapturingWebView(context: Context) : WebView(context) {
    val loadedUrls = ArrayList<String>()
    val loadedHtml = ArrayList<Pair<String?, String>>()
    val evaluatedScripts = ArrayList<String>()
    var pendingEvalCallback: ValueCallback<String>? = null
    var autoEvalResult: String? = null
    var canBackFlag = false
    var canForwardFlag = false
    var goBackCount = 0
    var goForwardCount = 0
    var reloadCount = 0
    var stopCount = 0
    var destroyedFlag = false
    var liveUrlValue: String? = null

    override fun loadUrl(url: String) {
        loadedUrls.add(url)
        liveUrlValue = url
    }

    override fun loadDataWithBaseURL(
        baseUrl: String?,
        data: String,
        mimeType: String?,
        encoding: String?,
        historyUrl: String?,
    ) {
        loadedHtml.add(baseUrl to data)
        liveUrlValue = baseUrl ?: "about:blank"
    }

    override fun reload() {
        reloadCount++
    }

    override fun stopLoading() {
        stopCount++
    }

    override fun canGoBack(): Boolean = canBackFlag

    override fun canGoForward(): Boolean = canForwardFlag

    override fun goBack() {
        goBackCount++
    }

    override fun goForward() {
        goForwardCount++
    }

    override fun getUrl(): String? = liveUrlValue

    override fun evaluateJavascript(script: String, resultCallback: ValueCallback<String>?) {
        evaluatedScripts.add(script)
        val auto = autoEvalResult
        if (auto != null) {
            resultCallback?.onReceiveValue(auto)
        } else {
            pendingEvalCallback = resultCallback
        }
    }

    override fun destroy() {
        destroyedFlag = true
    }
}

private fun fakeRequest(url: String, mainFrame: Boolean): WebResourceRequest = object : WebResourceRequest {
    override fun getUrl(): Uri = Uri.parse(url)
    override fun isForMainFrame(): Boolean = mainFrame
    override fun isRedirect(): Boolean = false
    override fun hasGesture(): Boolean = false
    override fun getMethod(): String = "GET"
    override fun getRequestHeaders(): MutableMap<String, String> = HashMap()
}

private fun fakeActivityBinding(activity: Activity): ActivityPluginBinding =
    Proxy.newProxyInstance(
        ActivityPluginBinding::class.java.classLoader,
        arrayOf(ActivityPluginBinding::class.java),
    ) { _, method, _ ->
        when (method.name) {
            "getActivity" -> activity
            else -> null
        }
    } as ActivityPluginBinding

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvWebViewFlutterPluginTest {
    private lateinit var context: Context
    private lateinit var messenger: RecordingBinaryMessenger
    private lateinit var registry: RecordingPlatformViewRegistry
    private lateinit var binding: FlutterPlugin.FlutterPluginBinding
    private lateinit var plugin: NvWebViewFlutterPlugin
    private val createdViews = ArrayList<CapturingWebView>()

    @Before
    fun setUp() {
        context = RuntimeEnvironment.getApplication()
        messenger = RecordingBinaryMessenger()
        registry = RecordingPlatformViewRegistry()
        createdViews.clear()
        plugin = NvWebViewFlutterPlugin(
            webViewFactory = { ctx -> CapturingWebView(ctx).also { createdViews.add(it) } },
        )
        val ctor = FlutterPlugin.FlutterPluginBinding::class.java.constructors.first { it.parameterCount == 7 }
        binding = ctor.newInstance(
            context,
            null,
            messenger,
            null,
            registry,
            null,
            null,
        ) as FlutterPlugin.FlutterPluginBinding
        plugin.onAttachedToEngine(binding)
        shadowOf(context.mainLooper).idle()
    }

    private fun invoke(method: String, args: Map<String, Any?>? = null): RecordingResult {
        val res = RecordingResult()
        plugin.onMethodCall(MethodCall(method, args), res)
        shadowOf(context.mainLooper).idle()
        return res
    }

    @Test
    fun registersChannelAndPlatformViewFactoryAndReportsCapabilities() {
        assertNotNull(registry.factories[NvWebViewFlutterPlugin.PLATFORM_VIEW_TYPE])
        val caps = invoke("capabilities")
        assertTrue(caps.successCalled)
        @Suppress("UNCHECKED_CAST")
        val map = caps.successValue as Map<String, Any?>
        assertEquals(true, map["supported"])
        assertEquals(true, map["supportsEvaluateScript"])
        assertEquals(true, map["supportsPostMessage"])
        assertEquals(true, map["supportsHistoryQuery"])
        assertEquals(true, map["supportsLoadHtml"])
    }

    @Test
    fun handlesSessionLifecycleNavigationHistoryAndUrlPolicyRejection() {
        val badCreate = invoke(
            "createSession",
            mapOf("sessionId" to 1, "initialUrl" to "javascript:alert(1)"),
        )
        assertEquals("NV_${WireCodec.ModStatus.INVALID_ARG.code}", badCreate.errorCode)
        assertEquals(0, plugin.activeSessionCount())

        val okCreate = invoke(
            "createSession",
            mapOf(
                "sessionId" to 1,
                "initialUrl" to "https://example.com",
                "allowsBackForward" to true,
                "javascriptEnabled" to true,
                "userAgent" to "NV/1.0",
            ),
        )
        assertTrue(okCreate.successCalled)
        assertEquals(1, plugin.activeSessionCount())
        val wv = createdViews.single()
        assertEquals(listOf("https://example.com"), wv.loadedUrls)

        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            invoke("navigate", mapOf("sessionId" to 1, "url" to "file:///etc/passwd")).errorCode,
        )
        assertTrue(invoke("navigate", mapOf("sessionId" to 1, "url" to "https://nativeview.dev")).successCalled)
        assertEquals("https://nativeview.dev", wv.loadedUrls.last())

        assertTrue(
            invoke("loadHtml", mapOf("sessionId" to 1, "html" to "<h1>Hi</h1>", "baseUrl" to "https://nativeview.dev"))
                .successCalled,
        )
        assertEquals("<h1>Hi</h1>", wv.loadedHtml.single().second)

        wv.canBackFlag = true
        wv.canForwardFlag = true
        assertTrue(invoke("goBack", mapOf("sessionId" to 1)).successCalled)
        assertTrue(invoke("goForward", mapOf("sessionId" to 1)).successCalled)
        assertEquals(1, wv.goBackCount)
        assertEquals(1, wv.goForwardCount)

        assertTrue(invoke("setAllowsBackForward", mapOf("sessionId" to 1, "enabled" to false)).successCalled)
        assertEquals(
            "NV_${WireCodec.ModStatus.PERMISSION_DENIED.code}",
            invoke("goBack", mapOf("sessionId" to 1)).errorCode,
        )

        assertTrue(invoke("reload", mapOf("sessionId" to 1)).successCalled)
        assertTrue(invoke("stopLoading", mapOf("sessionId" to 1)).successCalled)
        assertEquals(1, wv.reloadCount)
        assertEquals(1, wv.stopCount)

        assertTrue(invoke("destroySession", mapOf("sessionId" to 1)).successCalled)
        assertEquals(0, plugin.activeSessionCount())
        assertTrue(wv.destroyedFlag)
    }

    @Test
    fun mountsPlatformViewPreservesExplicitScrollableAndGuardsViewIdRemountOrder() {
        val factory = registry.factories[NvWebViewFlutterPlugin.PLATFORM_VIEW_TYPE]!!
        // Mount PlatformView BEFORE createSession arrives (async channel race).
        val pv = factory.create(context, 10, mapOf("sessionId" to 7, "scrollable" to false))
        shadowOf(context.mainLooper).idle()
        val container = pv.view as FrameLayout
        assertEquals(0, container.childCount)

        assertTrue(invoke("createSession", mapOf("sessionId" to 7, "initialUrl" to "https://race.example")).successCalled)
        assertEquals(1, container.childCount)
        val wv = createdViews.single()
        assertEquals(container, wv.parent)
        assertFalse(wv.isVerticalScrollBarEnabled)

        assertTrue(invoke("setScrollable", mapOf("sessionId" to 7, "scrollable" to true)).successCalled)
        assertTrue(wv.isVerticalScrollBarEnabled)

        // Disposing PlatformView detaches WebView without destroying the session.
        pv.dispose()
        shadowOf(context.mainLooper).idle()
        assertEquals(0, container.childCount)
        assertNull(wv.parent)
        assertEquals(1, plugin.activeSessionCount())
        assertFalse(wv.destroyedFlag)

        // Explicit session scrollable=true MUST NOT be clobbered by a new PV's creationParams scrollable=false.
        val pv2 = factory.create(context, 11, mapOf("sessionId" to 7, "scrollable" to false))
        shadowOf(context.mainLooper).idle()
        assertEquals(1, (pv2.view as FrameLayout).childCount)
        assertEquals(pv2.view, wv.parent)
        assertTrue(wv.isVerticalScrollBarEnabled)

        // Distinct viewId remount ordering: stale detachView(viewId=1) must NOT detach newer viewId=2.
        assertTrue(invoke("attachView", mapOf("sessionId" to 7, "viewId" to 1L, "scrollable" to true)).successCalled)
        assertTrue(invoke("attachView", mapOf("sessionId" to 7, "viewId" to 2L, "scrollable" to false)).successCalled)
        assertFalse(wv.isVerticalScrollBarEnabled)

        assertTrue(invoke("detachView", mapOf("sessionId" to 7, "viewId" to 1L)).successCalled)
        assertEquals("stale detachView for old viewId must be ignored", pv2.view, wv.parent)
        assertEquals(1, (pv2.view as FrameLayout).childCount)

        assertTrue(invoke("detachView", mapOf("sessionId" to 7, "viewId" to 2L)).successCalled)
        assertNull("matching detachView for active viewId detaches WebView", wv.parent)
        assertEquals(0, (pv2.view as FrameLayout).childCount)
    }

    @Test
    fun enforcesOversizedPostMessageJavascriptDisabledAndZeroRequestIdCancellation() {
        assertTrue(
            invoke("createSession", mapOf("sessionId" to 2, "initialUrl" to "", "javascriptEnabled" to true))
                .successCalled,
        )
        val wv = createdViews.last()

        // Oversized outbound postMessage (> 256 KiB) rejected with NV_-4 without invoking JS.
        val oversized = "a".repeat(NvWebviewPolicy.WEBVIEW_MAX_MESSAGE_BYTES + 1)
        val oversizedRes = invoke("postMessage", mapOf("sessionId" to 2, "message" to oversized))
        assertEquals("NV_${WireCodec.ModStatus.INVALID_ARG.code}", oversizedRes.errorCode)
        assertTrue(wv.evaluatedScripts.isEmpty())

        // requestId == 0 evaluation MUST be tracked and cancelled on destroySession.
        val zeroEvalDestroy = invoke(
            "evaluateScript",
            mapOf("sessionId" to 2, "script" to "slowZero()", "requestId" to 0L),
        )
        assertFalse(zeroEvalDestroy.successCalled)
        assertNull(zeroEvalDestroy.errorCode)
        val lateCallback = wv.pendingEvalCallback
        assertNotNull(lateCallback)

        assertTrue(invoke("destroySession", mapOf("sessionId" to 2)).successCalled)
        assertEquals("NV_${WireCodec.ModStatus.CANCELLED.code}", zeroEvalDestroy.errorCode)
        assertEquals(1, zeroEvalDestroy.errorCount)
        // Late callback firing after destroy must NOT double-complete result.
        lateCallback?.onReceiveValue("\"late\"")
        shadowOf(context.mainLooper).idle()
        assertEquals(0, zeroEvalDestroy.successCount)
        assertEquals(1, zeroEvalDestroy.errorCount)

        // javascriptEnabled == false blocks postMessage, evaluateScript, and inbound bridge messages.
        assertTrue(
            invoke("createSession", mapOf("sessionId" to 3, "initialUrl" to "", "javascriptEnabled" to false))
                .successCalled,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.PERMISSION_DENIED.code}",
            invoke("postMessage", mapOf("sessionId" to 3, "message" to "hi")).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.PERMISSION_DENIED.code}",
            invoke("evaluateScript", mapOf("sessionId" to 3, "script" to "1+1", "requestId" to 1L)).errorCode,
        )
        plugin.dispatchScriptMessageForTest(3, "blocked-inbound")
        shadowOf(context.mainLooper).idle()
        assertTrue(messenger.outgoingCalls.none { it.method == "onScriptMessage" })

        // requestId == 0 evaluation MUST also be cancelled on onDetachedFromEngine.
        assertTrue(
            invoke("createSession", mapOf("sessionId" to 4, "initialUrl" to "", "javascriptEnabled" to true))
                .successCalled,
        )
        val zeroEvalDetach = invoke(
            "evaluateScript",
            mapOf("sessionId" to 4, "script" to "slowDetach()", "requestId" to 0L),
        )
        assertNull(zeroEvalDetach.errorCode)
        plugin.onDetachedFromEngine(binding)
        shadowOf(context.mainLooper).idle()
        assertEquals("NV_${WireCodec.ModStatus.CANCELLED.code}", zeroEvalDetach.errorCode)
        assertEquals("NV_${WireCodec.ModStatus.NULL_HANDLE.code}", invoke("capabilities").errorCode)
    }

    @Test
    fun handlesShouldOverrideUrlLoadingOnReceivedErrorMainVsSubframeAndBackgroundPostMessageRace() {
        assertTrue(
            invoke("createSession", mapOf("sessionId" to 8, "initialUrl" to "", "javascriptEnabled" to true))
                .successCalled,
        )
        val wv = createdViews.single()
        val client = wv.webViewClient

        // shouldOverrideUrlLoading allows safe URLs, blocks unsafe URLs, and blocks everything after destroy.
        assertFalse(client.shouldOverrideUrlLoading(wv, fakeRequest("https://example.com/page", mainFrame = true)))
        assertTrue(client.shouldOverrideUrlLoading(wv, fakeRequest("javascript:alert(1)", mainFrame = true)))
        assertTrue(client.shouldOverrideUrlLoading(wv, fakeRequest("file:///etc/passwd", mainFrame = true)))

        // onReceivedError reports both main-frame and sub-frame errors with accurate isMainFrame flag.
        client.onReceivedError(wv, fakeRequest("https://example.com/main", mainFrame = true), null)
        client.onReceivedError(wv, fakeRequest("https://example.com/img.png", mainFrame = false), null)
        client.onReceivedHttpError(
            wv,
            fakeRequest("https://example.com/missing", mainFrame = false),
            WebResourceResponse("text/html", "utf-8", 404, "Not Found", emptyMap(), null),
        )
        shadowOf(context.mainLooper).idle()

        val errors = messenger.outgoingCalls.filter { it.method == "onNavigationError" }
        assertEquals(3, errors.size)
        assertEquals(true, (errors[0].arguments as Map<*, *>)["isMainFrame"])
        assertEquals(false, (errors[1].arguments as Map<*, *>)["isMainFrame"])
        assertEquals(404, (errors[2].arguments as Map<*, *>)["code"])
        assertEquals(false, (errors[2].arguments as Map<*, *>)["isMainFrame"])

        // Background-thread postMessage queued right before destroySession MUST be dropped when main runs.
        messenger.outgoingCalls.clear()
        val posted = CountDownLatch(1)
        val bgThread = Thread {
            plugin.dispatchScriptMessageForTest(8, "race-from-bg")
            posted.countDown()
        }
        bgThread.start()
        assertTrue(posted.await(5, TimeUnit.SECONDS))
        bgThread.join(5_000)

        // Destroy BEFORE idling the queued main-looper runnable from the background thread.
        val destroyRes = RecordingResult()
        plugin.onMethodCall(MethodCall("destroySession", mapOf("sessionId" to 8)), destroyRes)
        shadowOf(context.mainLooper).idle()
        assertTrue(destroyRes.successCalled)
        assertTrue(
            "queued background postMessage must be dropped after session.destroyed",
            messenger.outgoingCalls.none { it.method == "onScriptMessage" },
        )
        assertTrue(
            "shouldOverrideUrlLoading must fail closed when session is destroyed",
            client.shouldOverrideUrlLoading(wv, fakeRequest("https://example.com/after-destroy", mainFrame = true)),
        )
    }

    @Test
    fun updatesMutableContextWrapperAcrossActivityLifecycle() {
        assertTrue(
            invoke("createSession", mapOf("sessionId" to 9, "initialUrl" to "")).successCalled,
        )
        assertSame(context, plugin.sessionContextBaseForTest(9))

        val activity = Robolectric.buildActivity(Activity::class.java).create().get()
        plugin.onAttachedToActivity(fakeActivityBinding(activity))
        shadowOf(context.mainLooper).idle()
        assertSame(activity, plugin.sessionContextBaseForTest(9))

        plugin.onDetachedFromActivity()
        shadowOf(context.mainLooper).idle()
        assertSame(context, plugin.sessionContextBaseForTest(9))
    }

    @Test
    fun enforcesDataPartitionValidationMultiProfileAndEphemeralCleanup() {
        val assigned = ArrayList<String>()
        val deleted = ArrayList<String>()
        val stored = LinkedHashSet<String>(listOf("Default", "nv_eph_stale-orphan"))
        var supported = true
        var failBind = false
        val binder = object : io.github.nativeview.webview.WebViewProfileBinder {
            override fun isMultiProfileSupported(): Boolean = supported
            override fun setProfile(webView: WebView, profileName: String) {
                if (failBind) throw IllegalStateException("profile bind rejected")
                assigned.add(profileName)
                stored.add(profileName)
            }
            override fun deleteProfile(profileName: String) {
                deleted.add(profileName)
                stored.remove(profileName)
            }
            override fun listProfileNames(): List<String> = ArrayList(stored)
        }
        val isolatedPlugin = NvWebViewFlutterPlugin(
            webViewFactory = { ctx -> CapturingWebView(ctx) },
            profileBinder = binder,
        )
        isolatedPlugin.onAttachedToEngine(binding)
        shadowOf(context.mainLooper).idle()
        assertEquals(listOf("nv_eph_stale-orphan"), deleted)
        deleted.clear()

        fun call(method: String, args: Map<String, Any?>? = null): RecordingResult {
            val res = RecordingResult()
            isolatedPlugin.onMethodCall(MethodCall(method, args), res)
            shadowOf(context.mainLooper).idle()
            return res
        }

        // Invalid & non-String dataPartition rejected with NV_-4 (never ClassCastException).
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            call("createSession", mapOf("sessionId" to 20, "dataPartition" to "../escape")).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.INVALID_ARG.code}",
            call("createSession", mapOf("sessionId" to 20, "dataPartition" to 12345)).errorCode,
        )
        assertTrue(assigned.isEmpty())

        // Valid persistent dataPartition binds hashed `nv_part_<lower_prefix>_<xxh64>` and stays after destroySession.
        val expectedPart = io.github.nativeview.webview.WebViewProfileIsolation.formatPartitionProfileName("origin.a")
        assertTrue(
            call("createSession", mapOf("sessionId" to 21, "dataPartition" to "origin.a")).successCalled,
        )
        assertEquals(listOf(expectedPart), assigned)

        // Failed bindProfile on an existing sessionId MUST preserve the live existing session.
        val existingWv = isolatedPlugin.webViewForSession(21)!!
        failBind = true
        assertEquals(
            "NV_${WireCodec.ModStatus.UNSUPPORTED.code}",
            call("createSession", mapOf("sessionId" to 21, "dataPartition" to "origin.b")).errorCode,
        )
        assertSame(existingWv, isolatedPlugin.webViewForSession(21))
        failBind = false

        assertTrue(call("destroySession", mapOf("sessionId" to 21)).successCalled)
        assertTrue(deleted.isEmpty())

        // Ephemeral session binds UUID profile, sets LOAD_NO_CACHE, and deletes profile on destroy.
        assertTrue(
            call("createSession", mapOf("sessionId" to 22, "ephemeral" to true)).successCalled,
        )
        val ephProfile = assigned.last()
        assertTrue(ephProfile.startsWith("nv_eph_"))
        assertNotNull(java.util.UUID.fromString(ephProfile.removePrefix("nv_eph_")))
        assertEquals(
            android.webkit.WebSettings.LOAD_NO_CACHE,
            isolatedPlugin.webViewForSession(22)!!.settings.cacheMode,
        )
        assertTrue(call("destroySession", mapOf("sessionId" to 22)).successCalled)
        assertEquals(listOf(ephProfile), deleted)

        // MULTI_PROFILE unavailable fails safely with NV_-2 instead of leaking default cookies.
        supported = false
        assertEquals(
            "NV_${WireCodec.ModStatus.UNSUPPORTED.code}",
            call("createSession", mapOf("sessionId" to 23, "dataPartition" to "origin.b")).errorCode,
        )
        assertEquals(
            "NV_${WireCodec.ModStatus.UNSUPPORTED.code}",
            call("createSession", mapOf("sessionId" to 24, "ephemeral" to true)).errorCode,
        )
        isolatedPlugin.onDetachedFromEngine(binding)
        shadowOf(context.mainLooper).idle()
    }
}
