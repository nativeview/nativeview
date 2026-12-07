package io.github.nativeview.webview.flutter

import android.content.Context
import android.webkit.ValueCallback
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.widget.FrameLayout
import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.flutter.plugin.common.StandardMethodCodec
import io.flutter.plugin.platform.PlatformViewFactory
import io.flutter.plugin.platform.PlatformViewRegistry
import io.github.nativeview.host.WireCodec
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.nio.ByteBuffer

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
    var successCalled = false
    var successValue: Any? = null
    var errorCode: String? = null
    var errorMessage: String? = null
    var notImplementedCalled = false

    override fun success(result: Any?) {
        successCalled = true
        successValue = result
    }

    override fun error(errorCode: String, errorMessage: String?, errorDetails: Any?) {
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
    fun mountsPlatformViewBeforeAndAfterCreateSessionAndPreservesSessionOnDispose() {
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

        // Mounting a second PlatformView AFTER createSession mounts immediately.
        val pv2 = factory.create(context, 11, mapOf("sessionId" to 7, "scrollable" to true))
        shadowOf(context.mainLooper).idle()
        assertEquals(1, (pv2.view as FrameLayout).childCount)
        assertEquals(pv2.view, wv.parent)
    }

    @Test
    fun handlesPostMessageEvaluateScriptCancellationAndReverseCallbacks() {
        assertTrue(
            invoke(
                "createSession",
                mapOf("sessionId" to 2, "initialUrl" to "", "javascriptEnabled" to true),
            ).successCalled,
        )
        val wv = createdViews.single()

        assertTrue(invoke("postMessage", mapOf("sessionId" to 2, "message" to "hello \"world\"")).successCalled)
        assertTrue(wv.evaluatedScripts.single().contains("MessageEvent"))

        // Pre-cancelled tombstone.
        assertTrue(invoke("cancelEvaluateScript", mapOf("requestId" to 99L)).successCalled)
        val preCancelled = invoke(
            "evaluateScript",
            mapOf("sessionId" to 2, "script" to "1+1", "requestId" to 99L),
        )
        assertEquals("NV_${WireCodec.ModStatus.CANCELLED.code}", preCancelled.errorCode)

        // In-flight cancel.
        val inFlight = invoke(
            "evaluateScript",
            mapOf("sessionId" to 2, "script" to "slow()", "requestId" to 100L),
        )
        assertFalse(inFlight.successCalled)
        assertTrue(invoke("cancelEvaluateScript", mapOf("requestId" to 100L)).successCalled)
        assertEquals("NV_${WireCodec.ModStatus.CANCELLED.code}", inFlight.errorCode)

        // Successful evaluation with JSON string unwrapping.
        wv.autoEvalResult = "\"42\""
        val evalOk = invoke(
            "evaluateScript",
            mapOf("sessionId" to 2, "script" to "'42'", "requestId" to 101L),
        )
        assertTrue(evalOk.successCalled)
        assertEquals("42", evalOk.successValue)

        // Reverse callbacks: navigation start, progress, finish, error, script message.
        wv.canBackFlag = true
        wv.webViewClient.onPageStarted(wv, "https://cb.example", null)
        wv.webChromeClient?.onProgressChanged(wv, 50)
        wv.webViewClient.onPageFinished(wv, "https://cb.example")
        wv.webViewClient.onReceivedHttpError(
            wv,
            null,
            WebResourceResponse("text/html", "utf-8", 404, "Not Found", emptyMap(), null),
        )
        plugin.dispatchScriptMessageForTest(2, "from-js")
        shadowOf(context.mainLooper).idle()

        val methods = messenger.outgoingCalls.map { it.method }
        assertTrue(methods.containsAll(listOf("onNavigationStarted", "onProgressChanged", "onNavigationFinished", "onNavigationError", "onScriptMessage")))
        val finishedArgs = messenger.outgoingCalls.first { it.method == "onNavigationFinished" }.arguments as Map<*, *>
        assertEquals(true, finishedArgs["canGoBack"])
        assertEquals("https://cb.example", finishedArgs["url"])
        val progressArgs = messenger.outgoingCalls.first { it.method == "onProgressChanged" }.arguments as Map<*, *>
        assertEquals(5000, progressArgs["progressBps"])

        // Detach cleans up all sessions cleanly.
        plugin.onDetachedFromEngine(binding)
        shadowOf(context.mainLooper).idle()
        assertEquals(0, plugin.activeSessionCount())
        assertTrue(wv.destroyedFlag)
    }
}
