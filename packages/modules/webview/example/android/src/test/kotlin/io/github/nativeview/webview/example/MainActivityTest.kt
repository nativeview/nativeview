package io.github.nativeview.webview.example

import android.os.Build
import android.os.Looper
import android.view.View
import android.webkit.ValueCallback
import android.webkit.WebView
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.TextView
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NvWebviewPolicy
import io.github.nativeview.webview.AndroidWebViewHost
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import java.util.concurrent.atomic.AtomicReference

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class MainActivityTest {

    private fun <T : View> MainActivity.findByTag(tag: String): T {
        @Suppress("UNCHECKED_CAST")
        return window.decorView.findViewWithTag<View>(tag) as T
    }

    @Test
    fun launchCapabilitiesSessionLifecycleAndOnDestroyTeardown() {
        val activityController = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = activityController.get()

        // Policy summary exposes single-source NvWebviewPolicy byte limits.
        val policyText = activity.findByTag<TextView>(MainActivity.TAG_POLICY_SUMMARY).text.toString()
        assertTrue(policyText.contains(NvWebviewPolicy.WEBVIEW_MAX_URL_BYTES.toString()))
        assertTrue(policyText.contains(NvWebviewPolicy.WEBVIEW_MAX_MESSAGE_BYTES.toString()))

        // Capabilities queried on startup and active session mounted in stage FrameLayout.
        val caps = activity.controller.capabilities
        assertNotNull(caps)
        assertTrue(caps!!.supported)
        assertTrue(caps.supportsEvaluateScript)
        assertTrue(caps.supportsPostMessage)
        assertTrue(caps.supportsHistoryQuery)
        assertTrue(caps.supportsLoadHtml)

        val sid = activity.controller.activeSessionId
        assertTrue(sid > 0)
        assertEquals(1, activity.host.sessionCount())
        val stage = activity.findByTag<FrameLayout>(MainActivity.TAG_WEBVIEW_STAGE)
        val mountedWv = activity.controller.activeWebView()
        assertNotNull(mountedWv)
        assertSame(mountedWv, stage.getChildAt(0))
        assertTrue(activity.controller.navState.attached)
        assertEquals(Presets.DEFAULT_BASE_URL, activity.controller.currentUrl)

        // Close session detaches and destroys WebView cleanly.
        activity.findByTag<Button>(MainActivity.TAG_BTN_CLOSE_SESSION).performClick()
        assertEquals(0, activity.controller.activeSessionId)
        assertEquals(0, activity.host.sessionCount())
        assertEquals(0, stage.childCount)

        // Recreate session with custom User-Agent & DOM storage disabled.
        activity.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_DOM_STORAGE).isChecked = false
        activity.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_CUSTOM_UA).isChecked = true
        activity.findByTag<EditText>(MainActivity.TAG_INPUT_UA).setText("CustomNVAgent/2.0")
        activity.findByTag<Button>(MainActivity.TAG_BTN_CREATE_SESSION).performClick()

        val recreatedSid = activity.controller.activeSessionId
        assertTrue(recreatedSid > sid)
        assertEquals(1, activity.host.sessionCount())
        val recreatedWv = activity.controller.activeWebView()!!
        assertEquals("CustomNVAgent/2.0", recreatedWv.settings.userAgentString)
        assertFalse(recreatedWv.settings.domStorageEnabled)
        assertFalse(recreatedWv.settings.allowFileAccess)
        assertFalse(recreatedWv.settings.allowContentAccess)

        // Activity onDestroy closes session and tears down host cleanly without leaks.
        activityController.destroy()
        assertTrue(activity.controller.isShutdown)
        assertEquals(0, activity.host.sessionCount())
        assertEquals(0, stage.childCount)
    }

    @Test
    fun urlPresetsHtmlLoadingNavigationControlsAndSettingsWork() {
        val activityController = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = activityController.get()
        try {
            val wv = activity.controller.activeWebView()!!

            // Safe URL presets update URL bar and active WebView session.
            activity.findByTag<Button>("preset_about_blank").performClick()
            assertEquals("about:blank", activity.controller.currentUrl)
            assertNull(activity.controller.lastError)

            activity.findByTag<Button>("preset_nativeview_docs").performClick()
            assertEquals("https://nativeview.org/docs", activity.controller.currentUrl)
            assertNull(activity.controller.lastError)

            // Custom URL input navigation.
            activity.findByTag<EditText>(MainActivity.TAG_INPUT_URL).setText("https://example.com/guide")
            activity.findByTag<Button>(MainActivity.TAG_BTN_NAVIGATE).performClick()
            assertEquals("https://example.com/guide", activity.controller.currentUrl)

            // Load secondary HTML and reload/stop controls.
            activity.findByTag<Button>(MainActivity.TAG_BTN_LOAD_SECONDARY_HTML).performClick()
            val lastHtmlLoad = Shadows.shadowOf(wv).lastLoadDataWithBaseURL
            assertNotNull(lastHtmlLoad)
            assertEquals(Presets.DEFAULT_BASE_URL, lastHtmlLoad.baseUrl)
            assertEquals(Presets.secondaryHtml, lastHtmlLoad.data)
            assertNull(activity.controller.lastError)

            activity.findByTag<Button>(MainActivity.TAG_BTN_RELOAD).performClick()
            activity.findByTag<Button>(MainActivity.TAG_BTN_STOP).performClick()
            assertFalse(activity.controller.navState.isLoading)
            assertNull(activity.controller.lastError)

            // Disabling allowsBackForward rejects goBack/goForward with PERMISSION_DENIED.
            activity.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_BACK_FORWARD).isChecked = false
            activity.findByTag<Button>(MainActivity.TAG_BTN_BACK).performClick()
            assertEquals(WireCodec.ModStatus.PERMISSION_DENIED.code, activity.controller.lastErrorStatusCode)

            activity.findByTag<Button>(MainActivity.TAG_BTN_FORWARD).performClick()
            assertEquals(WireCodec.ModStatus.PERMISSION_DENIED.code, activity.controller.lastErrorStatusCode)

            // Re-enabling allowsBackForward allows navigation calls cleanly.
            activity.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_BACK_FORWARD).isChecked = true
            activity.findByTag<Button>(MainActivity.TAG_BTN_BACK).performClick()
            assertNull(activity.controller.lastError)
            activity.findByTag<Button>(MainActivity.TAG_BTN_FORWARD).performClick()
            assertNull(activity.controller.lastError)

            // Scrollable toggle updates live WebView overScrollMode.
            activity.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_SCROLLABLE).isChecked = false
            assertEquals(View.OVER_SCROLL_NEVER, wv.overScrollMode)
            activity.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_SCROLLABLE).isChecked = true
            assertEquals(View.OVER_SCROLL_IF_CONTENT_SCROLLS, wv.overScrollMode)
        } finally {
            activityController.destroy()
        }
    }

    @Test
    fun postMessageEventsLogClearAndJsDisabledEnforcement() {
        val activityController = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = activityController.get()
        try {
            val wv = activity.controller.activeWebView()!!

            // Outbound postMessage invokes JS MessageEvent dispatch on the hosted WebView.
            activity.findByTag<EditText>(MainActivity.TAG_INPUT_MESSAGE).setText("hello \"android\"")
            activity.findByTag<Button>(MainActivity.TAG_BTN_POST_MESSAGE).performClick()
            assertNull(activity.controller.lastError)
            assertEquals(
                "window.dispatchEvent(new MessageEvent('message',{data:\"hello \\\"android\\\"\"}));",
                Shadows.shadowOf(wv).lastEvaluatedJavascript,
            )

            // Simulate host WebViewClient lifecycle + inbound script message + error events.
            val client = Shadows.shadowOf(wv).webViewClient!!
            client.onPageStarted(wv, "https://nativeview.org/live", null)
            Shadows.shadowOf(wv).webChromeClient!!.onProgressChanged(wv, 60)
            activity.findByTag<Button>(MainActivity.TAG_BTN_REFRESH_STATUS).performClick()
            assertTrue(activity.controller.navState.isLoading)
            assertEquals(6000, activity.controller.navState.progressBps)

            client.onPageFinished(wv, "https://nativeview.org/live")
            assertFalse(activity.controller.navState.isLoading)
            assertEquals(10_000, activity.controller.navState.progressBps)

            activity.controller.onError(
                ShowcaseController.DEFAULT_SURFACE_TOKEN,
                activity.controller.activeSessionId,
                503,
                "Service Unavailable",
            )
            assertEquals(503, activity.controller.lastErrorStatusCode)

            activity.controller.onMessage(
                ShowcaseController.DEFAULT_SURFACE_TOKEN,
                activity.controller.activeSessionId,
                "js-ping #1 from NativeView Android Showcase",
            )
            assertEquals("js-ping #1 from NativeView Android Showcase", activity.controller.lastInboundMessage)

            val status = activity.findByTag<TextView>(MainActivity.TAG_STATUS_READOUT).text.toString()
            assertTrue(status.contains("https://nativeview.org/live"))
            assertTrue(status.contains("js-ping #1"))

            val logBeforeClear = activity.findByTag<TextView>(MainActivity.TAG_EVENT_LOG).text.toString()
            assertTrue(logBeforeClear.contains("EVT: loadStart"))
            assertTrue(logBeforeClear.contains("EVT: loadEnd"))
            assertTrue(logBeforeClear.contains("EVT: error"))
            assertTrue(logBeforeClear.contains("EVT: message"))

            // Clear Log empties the event log view cleanly.
            activity.findByTag<Button>(MainActivity.TAG_BTN_CLEAR_LOG).performClick()
            assertTrue(activity.controller.logEntries.isEmpty())
            assertEquals(
                "No WebView events yet.",
                activity.findByTag<TextView>(MainActivity.TAG_EVENT_LOG).text.toString(),
            )

            // Recreate session with JavaScript disabled -> postMessage and evaluateScript fail with PERMISSION_DENIED.
            activity.findByTag<CheckBox>(MainActivity.TAG_TOGGLE_JS).isChecked = false
            activity.findByTag<Button>(MainActivity.TAG_BTN_CREATE_SESSION).performClick()
            assertFalse(activity.controller.activeWebView()!!.settings.javaScriptEnabled)

            activity.findByTag<Button>(MainActivity.TAG_BTN_POST_MESSAGE).performClick()
            assertEquals(WireCodec.ModStatus.PERMISSION_DENIED.code, activity.controller.lastErrorStatusCode)

            activity.findByTag<Button>(MainActivity.TAG_BTN_EVAL_SCRIPT).performClick()
            assertEquals(WireCodec.ModStatus.PERMISSION_DENIED.code, activity.controller.lastEvalStatusCode)
        } finally {
            activityController.destroy()
        }
    }

    @Test
    fun evaluateScriptDeliversDecodedResultAndSupportsMidFlightAndPreCancel() {
        val ctx = RuntimeEnvironment.getApplication()
        val pendingCallbacks = ArrayList<Pair<String, ValueCallback<String>?>>()
        val customHost = AndroidWebViewHost(ctx) { c ->
            object : WebView(c) {
                override fun evaluateJavascript(script: String, resultCallback: ValueCallback<String>?) {
                    pendingCallbacks.add(script to resultCallback)
                }
            }
        }
        val controller = ShowcaseController(customHost)
        try {
            controller.createSession(initialUrl = "about:blank")

            // 1. Successful async evaluation unwraps JSON-encoded JS string result.
            val req1 = controller.evaluateScript("document.title")
            assertTrue(req1 > 0L)
            assertEquals(req1, controller.pendingEvalRequestId)
            assertEquals(1, pendingCallbacks.size)
            pendingCallbacks[0].second!!.onReceiveValue("\"NativeView Android Showcase\"")
            assertEquals(0L, controller.pendingEvalRequestId)
            assertEquals(WireCodec.ModStatus.OK.code, controller.lastEvalStatusCode)
            assertEquals("NativeView Android Showcase", controller.lastEvalResult)

            // 2. Mid-flight cancellation resolves once with CANCELLED; late callback ignored.
            val req2 = controller.evaluateScript("slowOperation()")
            assertEquals(req2, controller.pendingEvalRequestId)
            assertTrue(controller.cancelPendingEval())
            assertEquals(WireCodec.ModStatus.CANCELLED.code, controller.lastEvalStatusCode)
            assertNull(controller.lastEvalResult)
            pendingCallbacks[1].second!!.onReceiveValue("\"stale-result\"")
            assertEquals(WireCodec.ModStatus.CANCELLED.code, controller.lastEvalStatusCode)
            assertNull(controller.lastEvalResult)

            // 3. Pre-cancelled evaluation (cancelPendingEval with no in-flight request) resolves with CANCELLED.
            assertFalse(controller.cancelPendingEval())
            assertEquals(WireCodec.ModStatus.CANCELLED.code, controller.lastEvalStatusCode)
            assertTrue(controller.lastError!!.contains("CANCELLED"))
        } finally {
            controller.shutdown()
        }
        assertEquals(0, customHost.sessionCount())
    }

    @Test
    fun allSingleSourcePolicyProbesRejectWithInvalidArgWithoutMutatingActiveSession() {
        val activityController = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = activityController.get()
        try {
            activity.findByTag<Button>("preset_nativeview_docs").performClick()
            val stableSid = activity.controller.activeSessionId
            val stableUrl = activity.controller.currentUrl
            assertEquals("https://nativeview.org/docs", stableUrl)
            assertEquals(1, activity.host.sessionCount())

            for (probe in PolicyProbe.entries) {
                activity.findByTag<Button>("probe_${probe.tagKey}").performClick()
                assertEquals(
                    "probe ${probe.name} must fail with ModStatus.INVALID_ARG",
                    WireCodec.ModStatus.INVALID_ARG.code,
                    activity.controller.lastErrorStatusCode,
                )
                assertNotNull("probe ${probe.name} must record error text", activity.controller.lastError)
                assertTrue(
                    "probe ${probe.name} error text must include INVALID_ARG, got: ${activity.controller.lastError}",
                    activity.controller.lastError!!.contains("INVALID_ARG"),
                )
                // Active session, count, and URL stay completely intact after every rejected probe.
                assertEquals(stableSid, activity.controller.activeSessionId)
                assertEquals(1, activity.host.sessionCount())
                assertEquals(stableUrl, activity.host.currentUrl(ShowcaseController.DEFAULT_SURFACE_TOKEN, stableSid))
            }

            val logText = activity.findByTag<TextView>(MainActivity.TAG_EVENT_LOG).text.toString()
            assertTrue(logText.contains("ERR:"))
            assertTrue(logText.contains("INVALID_ARG"))
        } finally {
            activityController.destroy()
        }
    }

    @Test
    fun backgroundThreadOnMessageMarshalsToMainThreadAndUpdatesUiSafely() {
        val activityController = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = activityController.get()
        try {
            val sid = activity.controller.activeSessionId
            val workerError = AtomicReference<Throwable?>()
            val worker = Thread({
                try {
                    activity.controller.onMessage(
                        ShowcaseController.DEFAULT_SURFACE_TOKEN,
                        sid,
                        "bg-bridge-payload",
                    )
                } catch (t: Throwable) {
                    workerError.set(t)
                }
            }, "JavaBridge-Showcase-Test")
            worker.start()
            worker.join(5_000)
            assertNull(workerError.get())
            // Must not mutate controller or UI on the worker thread.
            assertNull(activity.controller.lastInboundMessage)

            Shadows.shadowOf(Looper.getMainLooper()).idle()
            assertEquals("bg-bridge-payload", activity.controller.lastInboundMessage)
            val status = activity.findByTag<TextView>(MainActivity.TAG_STATUS_READOUT).text.toString()
            assertTrue(status.contains("bg-bridge-payload"))
        } finally {
            activityController.destroy()
        }
    }

    @Test
    fun createSessionValidatesInitialUrlBeforeClosingExistingAndResetsStateOnFailure() {
        val ctx = RuntimeEnvironment.getApplication()
        var failNextCreate = false
        val pendingCallbacks = ArrayList<Pair<String, ValueCallback<String>?>>()
        val customHost = AndroidWebViewHost(ctx) { c ->
            if (failNextCreate) {
                throw IllegalStateException("simulated WebView factory failure")
            }
            object : WebView(c) {
                override fun evaluateJavascript(script: String, resultCallback: ValueCallback<String>?) {
                    pendingCallbacks.add(script to resultCallback)
                }
            }
        }
        val controller = ShowcaseController(customHost)
        try {
            controller.createSession(initialUrl = "https://nativeview.org/initial")
            val firstSid = controller.activeSessionId
            assertTrue(firstSid > 0)
            assertEquals("https://nativeview.org/initial", controller.currentUrl)

            // Invalid initialUrl must reject WITHOUT closing or mutating the active session.
            controller.createSession(initialUrl = "javascript:alert(1)")
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, controller.lastErrorStatus)
            assertEquals(firstSid, controller.activeSessionId)
            assertEquals(1, customHost.sessionCount())
            assertEquals("https://nativeview.org/initial", controller.currentUrl)

            // Replacing an active session with a pending eval resets activeSessionId before closeSession cancels it.
            val observedSidOnCancel = ArrayList<Int>()
            controller.evaluateScript("pending()")
            controller.onChanged = {
                if (controller.lastEvalStatusCode == WireCodec.ModStatus.CANCELLED.code) {
                    observedSidOnCancel.add(controller.activeSessionId)
                }
            }
            failNextCreate = true
            controller.createSession(initialUrl = "https://nativeview.org/second")
            assertTrue(observedSidOnCancel.isNotEmpty())
            assertTrue("every notification on cancel must observe activeSessionId == 0", observedSidOnCancel.all { it == 0 })
            assertEquals(0, controller.activeSessionId)
            assertEquals("", controller.currentUrl)
            assertEquals("", controller.pageTitle)
            assertFalse(controller.navState.attached)
            assertNotNull(controller.lastError)
        } finally {
            controller.shutdown()
        }
    }
}
