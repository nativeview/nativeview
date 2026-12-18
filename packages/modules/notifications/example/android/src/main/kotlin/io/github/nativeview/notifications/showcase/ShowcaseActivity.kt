package io.github.nativeview.notifications.showcase

import android.app.Activity
import android.content.Intent
import android.content.res.ColorStateList
import android.graphics.Typeface
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.widget.CheckBox
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import io.github.nativeview.hybrid.NotificationUrgency
import io.github.nativeview.notifications.AndroidNotificationsHost
import io.github.nativeview.notifications.generated.NvNotificationsPolicy
import io.github.nativeview.showcase.ShowcaseTheme
import io.github.nativeview.showcase.ShowcaseViews

/**
 * Standalone zero-AndroidX Android showcase Activity exercising [AndroidNotificationsHost]
 * directly on Android SDK Views.
 */
class ShowcaseActivity : Activity() {
    lateinit var controller: ShowcaseController
        private set

    internal lateinit var palette: ShowcaseTheme
        private set

    private lateinit var ui: ShowcaseViews

    private var skipInitialResumeRefresh = true

    private lateinit var idInput: EditText
    private lateinit var titleInput: EditText
    private lateinit var bodyInput: EditText
    private lateinit var silentCheck: CheckBox
    private lateinit var statusText: TextView
    private lateinit var capsText: TextView
    private lateinit var polledText: TextView
    private lateinit var logText: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = ShowcaseViews(this)
        palette = ui.theme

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

        val initialId = savedInstanceState?.getString(KEY_DRAFT_ID) ?: controller.lastPostedId
        val initialTitle = savedInstanceState?.getString(KEY_DRAFT_TITLE) ?: DEFAULT_TITLE
        val initialBody = savedInstanceState?.getString(KEY_DRAFT_BODY) ?: DEFAULT_BODY

        setContentView(buildUi(initialId, initialTitle, initialBody))
        controller.onChanged = {
            runOnUiThread {
                if (!isDestroyed && !isFinishing) {
                    renderState()
                }
            }
        }
        renderState()
        // A notification tap may have launched (or re-created) this Activity.
        controller.handleLaunchIntent(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        controller.handleLaunchIntent(intent)
    }

    override fun onResume() {
        super.onResume()
        if (skipInitialResumeRefresh) {
            skipInitialResumeRefresh = false
        } else {
            controller.refreshPermission()
        }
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
        if (::idInput.isInitialized) {
            outState.putString(KEY_DRAFT_ID, idInput.text.toString())
        }
        if (::titleInput.isInitialized) {
            outState.putString(KEY_DRAFT_TITLE, titleInput.text.toString())
        }
        if (::bodyInput.isInitialized) {
            outState.putString(KEY_DRAFT_BODY, bodyInput.text.toString())
        }
    }

    override fun onDestroy() {
        controller.dispose()
        super.onDestroy()
    }

    private fun buildUi(initialId: String, initialTitle: String, initialBody: String): View {
        val scroll = ScrollView(this).apply {
            contentDescription = TAG_ROOT
            setBackgroundColor(palette.rootBg)
        }
        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val p = ui.dp(16)
            setPadding(p, p, p, p)
        }
        scroll.addView(
            column,
            ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
        )

        column.addView(
            TextView(this).apply {
                contentDescription = TAG_HEADING
                text = "NV Notifications Showcase"
                textSize = 20f
                setTextColor(palette.primaryText)
                setTypeface(null, Typeface.BOLD)
            },
        )
        column.addView(
            TextView(this).apply {
                text = "AndroidNotificationsHost · Policy caps: id=${NvNotificationsPolicy.MAX_NOTIFICATION_ID_BYTES}B, " +
                    "title=${NvNotificationsPolicy.MAX_NOTIFICATION_TITLE_BYTES}B, " +
                    "body=${NvNotificationsPolicy.MAX_NOTIFICATION_BODY_BYTES}B, " +
                    "actions=${NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS}"
                textSize = 12f
                setTextColor(palette.secondaryText)
                setPadding(0, ui.dp(4), 0, ui.dp(12))
            },
        )

        val statusCard = ui.card("Permission & Status")
        statusText = TextView(this).apply {
            contentDescription = TAG_STATUS
            textSize = 13f
            setTextColor(palette.primaryText)
            typeface = Typeface.MONOSPACE
        }
        statusCard.addView(statusText)
        statusCard.addView(
            ui.actionRow(
                listOf(
                    "Check Perm" to { controller.refreshPermission() },
                    "Request Perm" to { controller.requestPermission() },
                    "Poll Events" to { controller.pollEvents() },
                    "Caps" to { controller.loadCapabilities() },
                ),
            ),
        )
        capsText = TextView(this).apply {
            contentDescription = TAG_CAPS
            textSize = 12f
            setTextColor(palette.secondaryText)
            typeface = Typeface.MONOSPACE
        }
        statusCard.addView(capsText)
        column.addView(statusCard)

        val composeCard = ui.card("Post & Cancel Notifications")
        idInput = ui.input(TAG_ID_INPUT, initialId, "Notification ID")
        titleInput = ui.input(TAG_TITLE_INPUT, initialTitle, "Title")
        bodyInput = ui.input(TAG_BODY_INPUT, initialBody, "Body")
        silentCheck = CheckBox(this).apply {
            contentDescription = TAG_SILENT_CHECK
            text = "Silent delivery"
            setTextColor(palette.primaryText)
            buttonTintList = ColorStateList.valueOf(palette.primaryText)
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
            ui.actionRow(
                NotificationUrgency.entries.map { level ->
                    "Urgency: ${level.name}" to {
                        controller.urgency = level
                        renderState()
                    }
                },
            ),
        )
        composeCard.addView(
            ui.actionRow(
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

        val v2Card = ui.card("Replies, Channels, Scheduling & Badges")
        v2Card.addView(
            ui.actionRow(
                listOf(
                    "Reply Demo" to { controller.postReplyDemo() },
                    "In 10 s" to { controller.scheduleIn(10) },
                    "Daily 09:00" to { controller.scheduleDaily(9, 0) },
                ),
            ),
        )
        v2Card.addView(
            ui.actionRow(
                listOf(
                    "Pending" to { controller.listPending() },
                    "Delivered" to { controller.listDelivered() },
                    "Badge 3" to { controller.setBadge(3) },
                    "Badge Off" to { controller.setBadge(null) },
                ),
            ),
        )
        column.addView(v2Card)

        val probeCard = ui.card("Single-Source Validation Probes (expect INVALID_ARG)")
        for (chunk in ValidationProbe.entries.chunked(2)) {
            probeCard.addView(
                ui.actionRow(
                    chunk.map { probe ->
                        probe.label to { controller.runValidationProbe(probe) }
                    },
                ),
            )
        }
        column.addView(probeCard)

        val polledCard = ui.card("Drained Notification Events (pollEvents)")
        polledText = TextView(this).apply {
            contentDescription = TAG_POLLED
            textSize = 12f
            setTextColor(palette.primaryText)
            typeface = Typeface.MONOSPACE
        }
        polledCard.addView(polledText)
        column.addView(polledCard)

        val logCard = ui.card("Operation Log")
        logCard.addView(
            ui.button("Clear Log") { controller.clearLog() },
        )
        logText = TextView(this).apply {
            contentDescription = TAG_LOG
            textSize = 12f
            setTextColor(palette.primaryText)
            typeface = Typeface.MONOSPACE
            setPadding(0, ui.dp(6), 0, 0)
        }
        logCard.addView(logText)
        column.addView(logCard)

        return scroll
    }

    fun renderState() {
        statusText.text =
            "permission=${controller.permission.name}  urgency=${controller.urgency.name}  silent=${controller.silent}\n" +
                "posted=${controller.postedCount}  pushWakes=${controller.pushWakeCount}\n" +
                "lastOp=${controller.lastOperation}" +
                (controller.lastError?.let { "\nerror=$it" } ?: "")

        polledText.text = controller.polledRecords.joinToString("\n") { rec ->
            "${rec.kind.name} id=${rec.id} actionId=${rec.actionId} actionIndex=${rec.actionIndex}" +
                " foreground=${rec.foreground}" +
                " remote=${rec.isRemote}" +
                (rec.replyText?.let { " reply=\"$it\"" } ?: "") +
                (rec.url?.let { " url=$it" } ?: "") +
                rec.data.joinToString("") { " data.${it.key}=${it.value}" }
        }.ifEmpty { "(no events drained yet)" }

        capsText.text = controller.capabilities?.let { ShowcaseController.describe(it) } ?: "(tap Caps to read capabilities)"

        logText.text = controller.events.joinToString("\n") { ev ->
            "#${ev.sequence} [${ev.action}] ${ev.status}: ${ev.detail}"
        }.ifEmpty { "(no events)" }
    }

    companion object {
        const val TAG_ROOT = "notifications_root"
        const val TAG_HEADING = "notifications_heading"
        const val TAG_STATUS = "notifications_status"
        const val TAG_CAPS = "notifications_caps"
        const val TAG_ID_INPUT = "notifications_id_input"
        const val TAG_TITLE_INPUT = "notifications_title_input"
        const val TAG_BODY_INPUT = "notifications_body_input"
        const val TAG_SILENT_CHECK = "notifications_silent_check"
        const val TAG_POLLED = "notifications_polled"
        const val TAG_LOG = "notifications_log"

        private const val DEFAULT_TITLE = "Build Finished"
        private const val DEFAULT_BODY = "All native checks passed on Android."

        private const val KEY_SILENT = "nv.notifications.silent"
        private const val KEY_URGENCY = "nv.notifications.urgency"
        private const val KEY_LAST_ID = "nv.notifications.last_id"
        private const val KEY_DRAFT_ID = "nv.notifications.draft_id"
        private const val KEY_DRAFT_TITLE = "nv.notifications.draft_title"
        private const val KEY_DRAFT_BODY = "nv.notifications.draft_body"
    }
}
