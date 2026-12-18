package io.github.nativeview.webview.example

import android.app.Activity
import android.graphics.Color
import android.graphics.Typeface
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import io.github.nativeview.showcase.statusName
import io.github.nativeview.webview.AndroidWebViewHost

class MainActivity : Activity() {
    internal lateinit var host: AndroidWebViewHost
    internal lateinit var controller: ShowcaseController

    private lateinit var stageContainer: FrameLayout
    private lateinit var urlInput: EditText
    private lateinit var userAgentInput: EditText
    private lateinit var messageInput: EditText
    private lateinit var scriptInput: EditText
    private lateinit var jsToggle: CheckBox
    private lateinit var domStorageToggle: CheckBox
    private lateinit var customUaToggle: CheckBox
    private lateinit var backForwardToggle: CheckBox
    private lateinit var scrollableToggle: CheckBox
    private lateinit var statusReadoutView: TextView
    private lateinit var logView: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        host = AndroidWebViewHost(this)
        controller = ShowcaseController(host, surfaceToken = ShowcaseController.DEFAULT_SURFACE_TOKEN)

        setContentView(buildUi())
        controller.onChanged = { renderState() }
        controller.attachStage(stageContainer)
        controller.queryCapabilities()
        controller.createSession(loadDefaultHtml = true)
        renderState()
    }

    override fun onDestroy() {
        if (::controller.isInitialized) {
            controller.shutdown()
        }
        super.onDestroy()
    }

    private fun buildUi(): View {
        val pad = dp(14)
        val container = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
        }

        container.addView(TextView(this).apply {
            text = "NativeView WebView (Android)"
            textSize = 20f
            setTypeface(null, Typeface.BOLD)
        })

        container.addView(TextView(this).apply {
            tag = TAG_POLICY_SUMMARY
            text = "Host: AndroidWebViewHost (android.webkit.WebView)\n${Presets.policySummary()}"
            textSize = 12f
            setPadding(0, dp(4), 0, dp(8))
        })

        stageContainer = FrameLayout(this).apply {
            tag = TAG_WEBVIEW_STAGE
            setBackgroundColor(Color.parseColor("#0F172A"))
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                dp(260),
            )
        }
        container.addView(stageContainer)

        container.addView(sectionHeader("Session & Capabilities"))
        container.addView(buttonRow(listOf(
            Button(this).apply {
                tag = TAG_BTN_CREATE_SESSION
                text = "Create Session"
                setOnClickListener {
                    controller.setCustomUserAgent(customUaToggle.isChecked, userAgentInput.text.toString())
                    controller.createSession(loadDefaultHtml = true)
                }
            },
            Button(this).apply {
                tag = TAG_BTN_CLOSE_SESSION
                text = "Close Session"
                setOnClickListener { controller.closeSession() }
            },
            Button(this).apply {
                tag = TAG_BTN_CAPABILITIES
                text = "Capabilities"
                setOnClickListener { controller.queryCapabilities() }
            },
        )))

        container.addView(sectionHeader("Navigation & Presets"))
        urlInput = EditText(this).apply {
            tag = TAG_INPUT_URL
            setText("https://nativeview.org/docs")
        }
        container.addView(urlInput)
        container.addView(buttonRow(listOf(
            Button(this).apply {
                tag = TAG_BTN_NAVIGATE
                text = "Go"
                setOnClickListener { controller.navigate(urlInput.text.toString()) }
            },
            Button(this).apply {
                tag = TAG_BTN_BACK
                text = "Back"
                setOnClickListener { controller.goBack() }
            },
            Button(this).apply {
                tag = TAG_BTN_FORWARD
                text = "Forward"
                setOnClickListener { controller.goForward() }
            },
            Button(this).apply {
                tag = TAG_BTN_RELOAD
                text = "Reload"
                setOnClickListener { controller.reload() }
            },
            Button(this).apply {
                tag = TAG_BTN_STOP
                text = "Stop"
                setOnClickListener { controller.stopLoading() }
            },
        )))

        container.addView(buttonRow(Presets.safeUrls.map { preset ->
            Button(this).apply {
                tag = "preset_${preset.tagKey}"
                text = preset.label
                setOnClickListener {
                    urlInput.setText(preset.url)
                    controller.navigate(preset.url)
                }
            }
        }))

        container.addView(buttonRow(listOf(
            Button(this).apply {
                tag = TAG_BTN_LOAD_HTML
                text = "Load Demo HTML"
                setOnClickListener {
                    controller.loadHtml(Presets.interactiveHtml, Presets.DEFAULT_BASE_URL, "Interactive HTML")
                }
            },
            Button(this).apply {
                tag = TAG_BTN_LOAD_SECONDARY_HTML
                text = "Load Secondary HTML"
                setOnClickListener {
                    controller.loadHtml(Presets.secondaryHtml, Presets.DEFAULT_BASE_URL, "Secondary HTML")
                }
            },
        )))

        container.addView(sectionHeader("Session Settings"))
        jsToggle = CheckBox(this).apply {
            tag = TAG_TOGGLE_JS
            text = "JavaScript Enabled (recreate session)"
            isChecked = controller.javascriptEnabled
            setOnCheckedChangeListener { _, checked -> controller.setJavascriptEnabled(checked) }
        }
        domStorageToggle = CheckBox(this).apply {
            tag = TAG_TOGGLE_DOM_STORAGE
            text = "DOM Storage Enabled"
            isChecked = controller.domStorageEnabled
            setOnCheckedChangeListener { _, checked -> controller.setDomStorageEnabled(checked) }
        }
        backForwardToggle = CheckBox(this).apply {
            tag = TAG_TOGGLE_BACK_FORWARD
            text = "Allows Back/Forward Navigation"
            isChecked = controller.allowsBackForward
            setOnCheckedChangeListener { _, checked -> controller.setAllowsBackForward(checked) }
        }
        scrollableToggle = CheckBox(this).apply {
            tag = TAG_TOGGLE_SCROLLABLE
            text = "Scrollable Stage"
            isChecked = controller.scrollable
            setOnCheckedChangeListener { _, checked -> controller.setScrollable(checked) }
        }
        customUaToggle = CheckBox(this).apply {
            tag = TAG_TOGGLE_CUSTOM_UA
            text = "Custom User-Agent (recreate session)"
            isChecked = controller.customUserAgentEnabled
            setOnCheckedChangeListener { _, checked ->
                controller.setCustomUserAgent(checked, userAgentInput.text.toString())
            }
        }
        userAgentInput = EditText(this).apply {
            tag = TAG_INPUT_UA
            setText(Presets.CUSTOM_USER_AGENT)
        }
        container.addView(jsToggle)
        container.addView(domStorageToggle)
        container.addView(backForwardToggle)
        container.addView(scrollableToggle)
        container.addView(customUaToggle)
        container.addView(userAgentInput)

        container.addView(sectionHeader("JS Bridge & Script Evaluation"))
        messageInput = EditText(this).apply {
            tag = TAG_INPUT_MESSAGE
            setText(Presets.DEFAULT_MESSAGE)
        }
        container.addView(messageInput)
        container.addView(buttonRow(listOf(
            Button(this).apply {
                tag = TAG_BTN_POST_MESSAGE
                text = "Post Message"
                setOnClickListener { controller.postMessage(messageInput.text.toString()) }
            },
        )))

        scriptInput = EditText(this).apply {
            tag = TAG_INPUT_SCRIPT
            setText(Presets.DEFAULT_SCRIPT)
        }
        container.addView(scriptInput)
        container.addView(buttonRow(listOf(
            Button(this).apply {
                tag = TAG_BTN_EVAL_SCRIPT
                text = "Evaluate Script"
                setOnClickListener { controller.evaluateScript(scriptInput.text.toString()) }
            },
            Button(this).apply {
                tag = TAG_BTN_CANCEL_EVAL
                text = "Cancel Eval"
                setOnClickListener { controller.cancelPendingEval() }
            },
        )))

        container.addView(sectionHeader("Policy Validation Probes (NvWebviewPolicy)"))
        val probes = PolicyProbe.entries
        for (start in probes.indices step 2) {
            val end = minOf(start + 2, probes.size)
            container.addView(buttonRow(probes.subList(start, end).map { probe ->
                Button(this).apply {
                    tag = "probe_${probe.tagKey}"
                    text = probe.label
                    setOnClickListener { controller.runPolicyProbe(probe) }
                }
            }))
        }

        container.addView(sectionHeader("Live Status"))
        statusReadoutView = TextView(this).apply {
            tag = TAG_STATUS_READOUT
            typeface = Typeface.MONOSPACE
            textSize = 12f
        }
        container.addView(statusReadoutView)

        container.addView(sectionHeader("Event & Operation Log"))
        container.addView(buttonRow(listOf(
            Button(this).apply {
                tag = TAG_BTN_REFRESH_STATUS
                text = "Refresh Status"
                setOnClickListener { controller.refreshSnapshot() }
            },
            Button(this).apply {
                tag = TAG_BTN_CLEAR_LOG
                text = "Clear Log"
                setOnClickListener { controller.clearLog() }
            },
        )))
        logView = TextView(this).apply {
            tag = TAG_EVENT_LOG
            typeface = Typeface.MONOSPACE
            textSize = 12f
        }
        container.addView(logView)

        return ScrollView(this).apply {
            addView(container)
        }
    }

    private fun sectionHeader(title: String): TextView = TextView(this).apply {
        text = title
        textSize = 15f
        setTypeface(null, Typeface.BOLD)
        setPadding(0, dp(12), 0, dp(4))
    }

    private fun buttonRow(buttons: List<Button>): View {
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            for (btn in buttons) {
                addView(btn)
            }
        }
        return HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            addView(
                row,
                ViewGroup.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                ),
            )
        }
    }

    private fun renderState() {
        if (isDestroyed || isFinishing) return
        val state = controller.navState
        val caps = controller.capabilities
        val lines = ArrayList<String>()
        lines.add(
            "Session: ${if (controller.activeSessionId > 0) "#${controller.activeSessionId}" else "<none>"} " +
                "| Attached: ${state.attached} | Ops: ${controller.operationCount}"
        )
        lines.add("URL: ${controller.currentUrl.ifEmpty { "<empty>" }}")
        lines.add("Title: ${controller.pageTitle.ifEmpty { "<none>" }}")
        lines.add(
            "Loading: ${state.isLoading} (${state.progressBps / 100}%) " +
                "| canGoBack=${state.canGoBack} | canGoForward=${state.canGoForward}"
        )
        if (caps != null) {
            lines.add(
                "Caps: supported=${caps.supported} eval=${caps.supportsEvaluateScript} " +
                    "msg=${caps.supportsPostMessage} history=${caps.supportsHistoryQuery} html=${caps.supportsLoadHtml}"
            )
        }
        controller.lastEvalStatusCode?.let { code ->
            lines.add(
                "Last Eval (#${controller.lastEvalRequestId}): ${statusName(code)} " +
                    "result=${controller.lastEvalResult ?: "<null>"}"
            )
        }
        controller.lastInboundMessage?.let { msg ->
            lines.add("Last Inbound Message: $msg")
        }
        lines.add("Last Op: ${controller.lastOperation}")
        controller.lastError?.let { err ->
            lines.add("Error: $err")
        }
        statusReadoutView.text = lines.joinToString("\n")

        val entries = controller.logEntries
        logView.text = if (entries.isEmpty()) {
            "No WebView events yet."
        } else {
            entries.joinToString("\n")
        }
    }

    private fun dp(value: Int): Int =
        (value * resources.displayMetrics.density).toInt()

    companion object {
        const val TAG_POLICY_SUMMARY = "policy_summary"
        const val TAG_WEBVIEW_STAGE = "webview_stage"
        const val TAG_BTN_CREATE_SESSION = "btn_create_session"
        const val TAG_BTN_CLOSE_SESSION = "btn_close_session"
        const val TAG_BTN_CAPABILITIES = "btn_capabilities"
        const val TAG_INPUT_URL = "input_url"
        const val TAG_BTN_NAVIGATE = "btn_navigate"
        const val TAG_BTN_BACK = "btn_back"
        const val TAG_BTN_FORWARD = "btn_forward"
        const val TAG_BTN_RELOAD = "btn_reload"
        const val TAG_BTN_STOP = "btn_stop"
        const val TAG_BTN_LOAD_HTML = "btn_load_html"
        const val TAG_BTN_LOAD_SECONDARY_HTML = "btn_load_secondary_html"
        const val TAG_TOGGLE_JS = "toggle_js"
        const val TAG_TOGGLE_DOM_STORAGE = "toggle_dom_storage"
        const val TAG_TOGGLE_BACK_FORWARD = "toggle_back_forward"
        const val TAG_TOGGLE_SCROLLABLE = "toggle_scrollable"
        const val TAG_TOGGLE_CUSTOM_UA = "toggle_custom_ua"
        const val TAG_INPUT_UA = "input_ua"
        const val TAG_INPUT_MESSAGE = "input_message"
        const val TAG_BTN_POST_MESSAGE = "btn_post_message"
        const val TAG_INPUT_SCRIPT = "input_script"
        const val TAG_BTN_EVAL_SCRIPT = "btn_eval_script"
        const val TAG_BTN_CANCEL_EVAL = "btn_cancel_eval"
        const val TAG_STATUS_READOUT = "status_readout"
        const val TAG_BTN_REFRESH_STATUS = "btn_refresh_status"
        const val TAG_BTN_CLEAR_LOG = "btn_clear_log"
        const val TAG_EVENT_LOG = "event_log"
    }
}
