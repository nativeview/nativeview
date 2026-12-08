package io.github.nativeview.linking.showcase

import android.app.Activity
import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import io.github.nativeview.linking.ActivityLinking
import io.github.nativeview.linking.NativeLinkingHost
import io.github.nativeview.linking.UrlValidator

/**
 * Standalone zero-AndroidX Android showcase Activity wiring [ActivityLinking],
 * [NativeLinkingHost.createIntentOpener], and single-source [UrlValidator] policy caps.
 */
class ShowcaseActivity : Activity() {
    lateinit var activityLinking: ActivityLinking
        private set
    lateinit var controller: ShowcaseController
        private set

    private lateinit var urlInput: EditText
    private lateinit var statusText: TextView
    private lateinit var inboundText: TextView
    private lateinit var logText: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        activityLinking = ActivityLinking.onCreate(this, savedInstanceState, intent)
        controller = ShowcaseController(NativeLinkingHost.createIntentOpener(this))

        val launchUrl = extractLaunchUrl(intent, savedInstanceState)
        controller.attachSurface(activityLinking.surfaceId(), launchUrl)

        setContentView(buildUi())
        renderState()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        activityLinking.onNewIntent(intent)
        controller.onIncomingIntentUrl(intent.dataString)
        renderState()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        activityLinking.onSaveInstanceState(outState)
    }

    override fun onDestroy() {
        activityLinking.onDestroy(isChangingConfigurations)
        super.onDestroy()
    }

    private fun buildUi(): View {
        val scroll = ScrollView(this).apply {
            setBackgroundColor(Color.parseColor("#F5F7FB"))
        }
        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val p = dp(16)
            setPadding(p, p, p, p)
        }
        scroll.addView(
            column,
            ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
        )

        column.addView(
            TextView(this).apply {
                text = "NV Linking Showcase"
                textSize = 20f
                setTypeface(null, Typeface.BOLD)
            },
        )
        column.addView(
            TextView(this).apply {
                text = "ActivityLinking + Intent.ACTION_VIEW + NvDeepLinkPolicy (${UrlValidator.maxUrlBytes()}B / ${UrlValidator.maxPendingUrls()} entries)"
                textSize = 12f
                setPadding(0, dp(4), 0, dp(12))
            },
        )

        val statusCard = makeCard("Session & Status")
        statusText = TextView(this).apply {
            contentDescription = TAG_STATUS
            textSize = 13f
            typeface = Typeface.MONOSPACE
        }
        statusCard.addView(statusText)
        column.addView(statusCard)

        val urlCard = makeCard("Outgoing URL Launcher (PackageManager / Intent.ACTION_VIEW)")
        urlInput = EditText(this).apply {
            contentDescription = TAG_URL_INPUT
            setText(UrlPreset.HTTPS.url)
            setSingleLine(true)
        }
        urlCard.addView(urlInput)
        urlCard.addView(
            makeButtonRow(
                listOf(
                    "canOpen" to {
                        controller.checkCanOpen(urlInput.text.toString())
                        renderState()
                    },
                    "openUrl" to {
                        controller.openUrl(urlInput.text.toString())
                        renderState()
                    },
                ),
            ),
        )
        urlCard.addView(
            makeButtonRow(
                UrlPreset.entries.map { preset ->
                    preset.label to {
                        urlInput.setText(preset.url)
                        controller.checkCanOpen(preset.url)
                        renderState()
                    }
                },
            ),
        )
        column.addView(urlCard)

        val probeCard = makeCard("Single-Source Validation Probes (expect INVALID_ARG)")
        val probes = ValidationProbe.entries
        for (chunk in probes.chunked(2)) {
            probeCard.addView(
                makeButtonRow(
                    chunk.map { probe ->
                        probe.label to {
                            controller.runValidationProbe(probe)
                            renderState()
                        }
                    },
                ),
            )
        }
        column.addView(probeCard)

        val inboundCard = makeCard("Inbound Deep Links (Launch Intent & onNewIntent)")
        inboundText = TextView(this).apply {
            contentDescription = TAG_INBOUND
            textSize = 12f
            typeface = Typeface.MONOSPACE
        }
        inboundCard.addView(inboundText)
        column.addView(inboundCard)

        val logCard = makeCard("Event Log")
        logCard.addView(
            Button(this).apply {
                text = "Clear Log"
                contentDescription = "btn:Clear Log"
                setOnClickListener {
                    controller.clearLog()
                    renderState()
                }
            },
        )
        logText = TextView(this).apply {
            contentDescription = TAG_LOG
            textSize = 12f
            typeface = Typeface.MONOSPACE
            setPadding(0, dp(6), 0, 0)
        }
        logCard.addView(logText)
        column.addView(logCard)

        return scroll
    }

    private fun makeCard(title: String): LinearLayout {
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val p = dp(12)
            setPadding(p, p, p, p)
            background = GradientDrawable().apply {
                cornerRadius = dp(10).toFloat()
                setColor(Color.WHITE)
                setStroke(dp(1), Color.parseColor("#D6DCE8"))
            }
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply {
                bottomMargin = dp(12)
            }
        }
        card.addView(
            TextView(this).apply {
                text = title
                textSize = 14f
                setTypeface(null, Typeface.BOLD)
                setPadding(0, 0, 0, dp(6))
            },
        )
        return card
    }

    private fun makeButtonRow(actions: List<Pair<String, () -> Unit>>): LinearLayout {
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, dp(4), 0, dp(4))
        }
        for ((label, handler) in actions) {
            row.addView(
                Button(this).apply {
                    text = label
                    contentDescription = "btn:$label"
                    textSize = 11f
                    isAllCaps = false
                    layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                        marginEnd = dp(4)
                    }
                    setOnClickListener { handler() }
                },
            )
        }
        return row
    }

    fun renderState() {
        val canOpenSummary = controller.lastCanOpenResult?.let { "$it (${controller.lastCanOpenUrl})" } ?: "none"
        statusText.text =
            "surfaceId=${controller.surfaceId}  opened=${controller.openedCount}\n" +
                "initialUrl=${controller.initialUrl ?: "(none)"}\n" +
                "canOpen=$canOpenSummary\n" +
                "lastOp=${controller.lastOperation}" +
                (controller.lastError?.let { "\nerror=$it" } ?: "")

        inboundText.text = controller.inboundHistory.joinToString("\n")
            .ifEmpty { "(no deep links delivered yet)" }

        logText.text = controller.events.joinToString("\n") { ev ->
            "#${ev.sequence} [${ev.action}] ${ev.status}: ${ev.detail}"
        }.ifEmpty { "(no events)" }
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt().coerceAtLeast(1)

    companion object {
        const val TAG_STATUS = "linking_status"
        const val TAG_URL_INPUT = "linking_url_input"
        const val TAG_INBOUND = "linking_inbound"
        const val TAG_LOG = "linking_log"

        private const val SAVED_LATEST_URL_KEY = "io.github.nativeview.linking.latest_url"

        internal fun extractLaunchUrl(intent: Intent?, savedInstanceState: Bundle?): String? {
            val saved = savedInstanceState?.getString(SAVED_LATEST_URL_KEY)
            if (saved != null) return saved
            if (intent == null) return null
            if ((intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0) return null
            return intent.dataString
        }
    }
}
