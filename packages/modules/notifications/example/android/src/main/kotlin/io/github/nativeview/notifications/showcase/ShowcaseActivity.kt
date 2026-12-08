package io.github.nativeview.notifications.showcase

import android.app.Activity
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import io.github.nativeview.hybrid.NotificationUrgency
import io.github.nativeview.notifications.AndroidNotificationsHost
import io.github.nativeview.notifications.generated.NvNotificationsPolicy

/**
 * Standalone zero-AndroidX Android showcase Activity exercising [AndroidNotificationsHost]
 * directly on Android SDK Views.
 */
class ShowcaseActivity : Activity() {
    lateinit var controller: ShowcaseController
        private set

    private lateinit var idInput: EditText
    private lateinit var titleInput: EditText
    private lateinit var bodyInput: EditText
    private lateinit var silentCheck: CheckBox
    private lateinit var statusText: TextView
    private lateinit var polledText: TextView
    private lateinit var logText: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val host = AndroidNotificationsHost(
            context = applicationContext,
            smallIconResId = android.R.drawable.ic_dialog_info,
            activity = this,
        )
        controller = ShowcaseController(host)
        savedInstanceState?.let { state ->
            controller.silent = state.getBoolean(KEY_SILENT, false)
            controller.urgency = NotificationUrgency.fromRaw(state.getInt(KEY_URGENCY, NotificationUrgency.Normal.rawValue))
            controller.lastPostedId = state.getString(KEY_LAST_ID) ?: "nv-demo-1"
        }

        setContentView(buildUi())
        controller.onChanged = { renderState() }
        renderState()
    }

    @Suppress("DEPRECATION")
    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        controller.host.onRequestPermissionsResult(requestCode, permissions, grantResults)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(KEY_SILENT, controller.silent)
        outState.putInt(KEY_URGENCY, controller.urgency.rawValue)
        outState.putString(KEY_LAST_ID, controller.lastPostedId)
    }

    override fun onDestroy() {
        controller.dispose()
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
                text = "NV Notifications Showcase"
                textSize = 20f
                setTypeface(null, Typeface.BOLD)
            },
        )
        column.addView(
            TextView(this).apply {
                text = "AndroidNotificationsHost · Policy caps: id=${NvNotificationsPolicy.MAX_NOTIFICATION_ID_BYTES}B, " +
                    "title=${NvNotificationsPolicy.MAX_NOTIFICATION_TITLE_BYTES}B, " +
                    "body=${NvNotificationsPolicy.MAX_NOTIFICATION_BODY_BYTES}B, " +
                    "actions=${NvNotificationsPolicy.MAX_NOTIFICATION_ACTION_LABELS}"
                textSize = 12f
                setPadding(0, dp(4), 0, dp(12))
            },
        )

        val statusCard = makeCard("Permission & Status")
        statusText = TextView(this).apply {
            contentDescription = TAG_STATUS
            textSize = 13f
            typeface = Typeface.MONOSPACE
        }
        statusCard.addView(statusText)
        statusCard.addView(
            makeButtonRow(
                listOf(
                    "Check Perm" to { controller.refreshPermission() },
                    "Request Perm" to { controller.requestPermission() },
                    "Poll Events" to { controller.pollEvents() },
                ),
            ),
        )
        column.addView(statusCard)

        val composeCard = makeCard("Post & Cancel Notifications")
        idInput = EditText(this).apply {
            contentDescription = TAG_ID_INPUT
            setText(controller.lastPostedId)
            hint = "Notification ID"
            setSingleLine(true)
        }
        titleInput = EditText(this).apply {
            contentDescription = TAG_TITLE_INPUT
            setText("Build Finished")
            hint = "Title"
            setSingleLine(true)
        }
        bodyInput = EditText(this).apply {
            contentDescription = TAG_BODY_INPUT
            setText("All native checks passed on Android.")
            hint = "Body"
            setSingleLine(true)
        }
        silentCheck = CheckBox(this).apply {
            contentDescription = TAG_SILENT_CHECK
            text = "Silent delivery"
            isChecked = controller.silent
            setOnCheckedChangeListener { _, checked ->
                controller.silent = checked
                renderState()
            }
        }
        composeCard.addView(idInput)
        composeCard.addView(titleInput)
        composeCard.addView(bodyInput)
        composeCard.addView(silentCheck)
        composeCard.addView(
            makeButtonRow(
                NotificationUrgency.entries.map { level ->
                    "Urgency: ${level.name}" to {
                        controller.urgency = level
                        renderState()
                    }
                },
            ),
        )
        composeCard.addView(
            makeButtonRow(
                listOf(
                    "Post" to {
                        controller.postNotification(
                            id = idInput.text.toString(),
                            title = titleInput.text.toString(),
                            body = bodyInput.text.toString(),
                        )
                    },
                    "Cancel ID" to { controller.cancelById(idInput.text.toString()) },
                    "Cancel All" to { controller.cancelAll() },
                ),
            ),
        )
        column.addView(composeCard)

        val probeCard = makeCard("Single-Source Validation Probes (expect INVALID_ARG)")
        for (chunk in ValidationProbe.entries.chunked(2)) {
            probeCard.addView(
                makeButtonRow(
                    chunk.map { probe ->
                        probe.label to { controller.runValidationProbe(probe) }
                    },
                ),
            )
        }
        column.addView(probeCard)

        val polledCard = makeCard("Drained Notification Events (pollEvents)")
        polledText = TextView(this).apply {
            contentDescription = TAG_POLLED
            textSize = 12f
            typeface = Typeface.MONOSPACE
        }
        polledCard.addView(polledText)
        column.addView(polledCard)

        val logCard = makeCard("Operation Log")
        logCard.addView(
            Button(this).apply {
                text = "Clear Log"
                contentDescription = "btn:Clear Log"
                setOnClickListener { controller.clearLog() }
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

    private fun makeCard(heading: String): LinearLayout {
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
                text = heading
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
        statusText.text =
            "permission=${controller.permission.name}  urgency=${controller.urgency.name}  silent=${controller.silent}\n" +
                "posted=${controller.postedCount}  pushWakes=${controller.pushWakeCount}\n" +
                "lastOp=${controller.lastOperation}" +
                (controller.lastError?.let { "\nerror=$it" } ?: "")

        polledText.text = controller.polledRecords.joinToString("\n") { rec ->
            "${rec.kind.name} id=${rec.id} actionIndex=${rec.actionIndex}"
        }.ifEmpty { "(no events drained yet)" }

        logText.text = controller.events.joinToString("\n") { ev ->
            "#${ev.sequence} [${ev.action}] ${ev.status}: ${ev.detail}"
        }.ifEmpty { "(no events)" }
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt().coerceAtLeast(1)

    companion object {
        const val TAG_STATUS = "notifications_status"
        const val TAG_ID_INPUT = "notifications_id_input"
        const val TAG_TITLE_INPUT = "notifications_title_input"
        const val TAG_BODY_INPUT = "notifications_body_input"
        const val TAG_SILENT_CHECK = "notifications_silent_check"
        const val TAG_POLLED = "notifications_polled"
        const val TAG_LOG = "notifications_log"

        private const val KEY_SILENT = "nv.notifications.silent"
        private const val KEY_URGENCY = "nv.notifications.urgency"
        private const val KEY_LAST_ID = "nv.notifications.last_id"
    }
}
