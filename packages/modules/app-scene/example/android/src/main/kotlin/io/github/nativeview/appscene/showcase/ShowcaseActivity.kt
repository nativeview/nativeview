package io.github.nativeview.appscene.showcase

import android.app.Activity
import android.content.res.ColorStateList
import android.content.res.Configuration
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
import io.github.nativeview.hybrid.AppPresence
import io.github.nativeview.hybrid.NvAppSceneSurfacePolicy
import io.github.nativeview.hybrid.SceneState
import kotlin.math.roundToInt

internal data class ShowcasePalette(
    val isDark: Boolean,
    val rootBg: Int,
    val cardBg: Int,
    val cardBorder: Int,
    val primaryText: Int,
    val secondaryText: Int,
    val hintText: Int,
    val inputBg: Int,
    val inputBorder: Int,
    val buttonBg: Int,
    val buttonText: Int,
) {
    companion object {
        val Light = ShowcasePalette(
            isDark = false,
            rootBg = Color.parseColor("#F5F7FB"),
            cardBg = Color.parseColor("#FFFFFF"),
            cardBorder = Color.parseColor("#D6DCE8"),
            primaryText = Color.parseColor("#111827"),
            secondaryText = Color.parseColor("#4B5563"),
            hintText = Color.parseColor("#6B7280"),
            inputBg = Color.parseColor("#F9FAFB"),
            inputBorder = Color.parseColor("#CBD5E1"),
            buttonBg = Color.parseColor("#E2E8F0"),
            buttonText = Color.parseColor("#0F172A"),
        )

        val Dark = ShowcasePalette(
            isDark = true,
            rootBg = Color.parseColor("#0F172A"),
            cardBg = Color.parseColor("#1E293B"),
            cardBorder = Color.parseColor("#334155"),
            primaryText = Color.parseColor("#F8FAFC"),
            secondaryText = Color.parseColor("#CBD5E1"),
            hintText = Color.parseColor("#94A3B8"),
            inputBg = Color.parseColor("#0F172A"),
            inputBorder = Color.parseColor("#475569"),
            buttonBg = Color.parseColor("#334155"),
            buttonText = Color.parseColor("#F8FAFC"),
        )
    }
}

/**
 * Standalone zero-AndroidX Android showcase Activity driving [io.github.nativeview.appscene.AndroidAppSceneHost].
 */
class ShowcaseActivity : Activity() {
    lateinit var controller: ShowcaseController
        private set

    internal lateinit var palette: ShowcasePalette
        private set

    private lateinit var badgeInput: EditText
    private lateinit var titleInput: EditText
    private lateinit var vetoCheck: CheckBox
    private lateinit var statusText: TextView
    private lateinit var displaysText: TextView
    private lateinit var surfacesText: TextView
    private lateinit var logText: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val isDark = (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
            Configuration.UI_MODE_NIGHT_YES
        palette = if (isDark) ShowcasePalette.Dark else ShowcasePalette.Light

        controller = ShowcaseController(context = applicationContext, activity = this)
        savedInstanceState?.let { state ->
            controller.vetoCloseRequests = state.getBoolean(KEY_VETO, false)
        }

        val initialBadge = savedInstanceState?.getString(KEY_DRAFT_BADGE) ?: "3"
        val initialTitle = savedInstanceState?.getString(KEY_DRAFT_TITLE) ?: DEFAULT_SURFACE_TITLE

        setContentView(buildUi(initialBadge, initialTitle))
        controller.onChanged = {
            runOnUiThread {
                if (!isDestroyed && !isFinishing) {
                    renderState()
                }
            }
        }
        renderState()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(KEY_VETO, controller.vetoCloseRequests)
        if (::badgeInput.isInitialized) {
            outState.putString(KEY_DRAFT_BADGE, badgeInput.text.toString())
        }
        if (::titleInput.isInitialized) {
            outState.putString(KEY_DRAFT_TITLE, titleInput.text.toString())
        }
    }

    override fun onDestroy() {
        controller.dispose()
        super.onDestroy()
    }

    private fun buildUi(initialBadge: String, initialTitle: String): View {
        val scroll = ScrollView(this).apply {
            contentDescription = TAG_ROOT
            setBackgroundColor(palette.rootBg)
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
                contentDescription = TAG_HEADING
                text = "NV App Scene Showcase"
                textSize = 20f
                setTextColor(palette.primaryText)
                setTypeface(null, Typeface.BOLD)
            },
        )
        column.addView(
            TextView(this).apply {
                text = "AndroidAppSceneHost · Policy caps: key=${NvAppSceneSurfacePolicy.MAX_SURFACE_KEY_BYTES}B, " +
                    "title=${NvAppSceneSurfacePolicy.MAX_WINDOW_TITLE_BYTES}B, " +
                    "badge=${NvAppSceneSurfacePolicy.MAX_APP_BADGE_BYTES}B"
                textSize = 12f
                setTextColor(palette.secondaryText)
                setPadding(0, dp(4), 0, dp(12))
            },
        )

        val statusCard = makeCard("Capabilities & Displays")
        statusText = TextView(this).apply {
            contentDescription = TAG_STATUS
            textSize = 12f
            setTextColor(palette.primaryText)
            typeface = Typeface.MONOSPACE
        }
        displaysText = TextView(this).apply {
            contentDescription = TAG_DISPLAYS
            textSize = 12f
            setTextColor(palette.secondaryText)
            typeface = Typeface.MONOSPACE
            setPadding(0, dp(6), 0, dp(4))
        }
        statusCard.addView(statusText)
        statusCard.addView(displaysText)
        statusCard.addView(
            makeButtonRow(
                listOf(
                    "Refresh Caps & Displays" to { controller.refreshCapabilitiesAndDisplays() },
                ),
            ),
        )
        column.addView(statusCard)

        val badgeCard = makeCard("App Badge & Presence")
        badgeInput = makeInput(TAG_BADGE_INPUT, initialBadge, "Badge label")
        badgeCard.addView(badgeInput)
        badgeCard.addView(
            makeButtonRow(
                listOf(
                    "Set Badge" to { controller.setAppBadge(badgeInput.text.toString()) },
                    "Clear Badge" to { controller.setAppBadge(null) },
                ),
            ),
        )
        badgeCard.addView(
            makeButtonRow(
                listOf(
                    "Standard" to { controller.setAppPresence(AppPresence.Standard) },
                    "Accessory" to { controller.setAppPresence(AppPresence.Accessory) },
                    "Adaptive" to { controller.setAppPresence(AppPresence.Adaptive) },
                ),
            ),
        )
        column.addView(badgeCard)

        val surfaceCard = makeCard("Surfaces (Primary, Secondary, Sheet, PiP)")
        surfaceCard.addView(
            makeButtonRow(
                listOf(
                    "Open Primary" to { controller.openPrimary() },
                    "Open Secondary" to { controller.openSecondary() },
                ),
            ),
        )
        surfaceCard.addView(
            makeButtonRow(
                listOf(
                    "Open Sheet" to { controller.openSheet(hibernateOnDismiss = false) },
                    "Toggle Sheet" to { controller.toggleSheet(hibernateOnDismiss = true) },
                    "Open PiP" to { controller.openPip() },
                ),
            ),
        )
        vetoCheck = CheckBox(this).apply {
            contentDescription = TAG_VETO_CHECK
            text = "Veto CloseRequested (respondCloseRequest(allow=false))"
            setTextColor(palette.primaryText)
            buttonTintList = ColorStateList.valueOf(palette.primaryText)
            isChecked = controller.vetoCloseRequests
            setOnCheckedChangeListener { _, checked ->
                controller.vetoCloseRequests = checked
                renderState()
            }
        }
        surfaceCard.addView(vetoCheck)
        surfacesText = TextView(this).apply {
            contentDescription = TAG_SURFACES
            textSize = 12f
            setTextColor(palette.primaryText)
            typeface = Typeface.MONOSPACE
            setPadding(0, dp(4), 0, dp(4))
        }
        surfaceCard.addView(surfacesText)
        column.addView(surfaceCard)

        val controlCard = makeCard("Selected Surface Controls")
        titleInput = makeInput(TAG_TITLE_INPUT, initialTitle, "Surface title")
        controlCard.addView(titleInput)
        controlCard.addView(
            makeButtonRow(
                listOf(
                    "Set Title" to {
                        controller.selectedSurface?.let { controller.setSurfaceTitle(it.id, titleInput.text.toString()) }
                    },
                    "Focus" to {
                        controller.selectedSurface?.let { controller.focusSurface(it.id) }
                    },
                    "Bump Bounds" to {
                        controller.selectedSurface?.let { controller.bumpSurfaceBounds(it.id) }
                    },
                ),
            ),
        )
        controlCard.addView(
            makeButtonRow(
                listOf(
                    "Normal" to {
                        controller.selectedSurface?.let { controller.setSurfaceState(it.id, SceneState.Normal) }
                    },
                    "Minimized" to {
                        controller.selectedSurface?.let { controller.setSurfaceState(it.id, SceneState.Minimized) }
                    },
                    "Hibernated" to {
                        controller.selectedSurface?.let { controller.setSurfaceState(it.id, SceneState.Hibernated) }
                    },
                ),
            ),
        )
        controlCard.addView(
            makeButtonRow(
                listOf(
                    "Request Close" to {
                        controller.selectedSurface?.let { controller.closeSurface(it.id, force = false) }
                    },
                    "Force Close" to {
                        controller.selectedSurface?.let { controller.closeSurface(it.id, force = true) }
                    },
                ),
            ),
        )
        column.addView(controlCard)

        val probeCard = makeCard("Policy Validation Probes (expect INVALID_ARG)")
        probeCard.addView(
            makeButtonRow(
                listOf(
                    "Run All ${ValidationProbe.entries.size} Probes" to { controller.runAllValidationProbes() },
                ),
            ),
        )
        for (chunk in ValidationProbe.entries.chunked(3)) {
            probeCard.addView(
                makeButtonRow(
                    chunk.map { probe ->
                        probe.label to { controller.runValidationProbe(probe) }
                    },
                ),
            )
        }
        column.addView(probeCard)

        val logCard = makeCard("Event & Operation Log")
        logCard.addView(makeButton("Clear Log") { controller.clearLog() })
        logText = TextView(this).apply {
            contentDescription = TAG_LOG
            textSize = 12f
            setTextColor(palette.primaryText)
            typeface = Typeface.MONOSPACE
            setPadding(0, dp(6), 0, 0)
        }
        logCard.addView(logText)
        column.addView(logCard)

        return scroll
    }

    private fun makeInput(desc: String, initialValue: String, hintText: String): EditText {
        return EditText(this).apply {
            contentDescription = desc
            setText(initialValue)
            hint = hintText
            setSingleLine(true)
            setTextColor(palette.primaryText)
            setHintTextColor(palette.hintText)
            val hPad = dp(10)
            val vPad = dp(8)
            setPadding(hPad, vPad, hPad, vPad)
            background = GradientDrawable().apply {
                cornerRadius = dp(6).toFloat()
                setColor(palette.inputBg)
                setStroke(dp(1), palette.inputBorder)
            }
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply {
                bottomMargin = dp(8)
            }
        }
    }

    private fun makeCard(heading: String): LinearLayout {
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val p = dp(12)
            setPadding(p, p, p, p)
            background = GradientDrawable().apply {
                cornerRadius = dp(10).toFloat()
                setColor(palette.cardBg)
                setStroke(dp(1), palette.cardBorder)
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
                setTextColor(palette.primaryText)
                setTypeface(null, Typeface.BOLD)
                setPadding(0, 0, 0, dp(6))
            },
        )
        return card
    }

    private fun makeButton(label: String, handler: () -> Unit): Button {
        return Button(this).apply {
            text = label
            contentDescription = "btn:$label"
            textSize = 11f
            isAllCaps = false
            setTextColor(palette.buttonText)
            val hPad = dp(8)
            val vPad = dp(6)
            setPadding(hPad, vPad, hPad, vPad)
            minHeight = dp(36)
            minimumHeight = dp(36)
            background = GradientDrawable().apply {
                cornerRadius = dp(6).toFloat()
                setColor(palette.buttonBg)
                setStroke(dp(1), palette.cardBorder)
            }
            setOnClickListener { handler() }
        }
    }

    private fun makeButtonRow(actions: List<Pair<String, () -> Unit>>): LinearLayout {
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, dp(4), 0, dp(4))
        }
        for ((label, handler) in actions) {
            row.addView(
                makeButton(label, handler).apply {
                    layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                        marginEnd = dp(4)
                    }
                },
            )
        }
        return row
    }

    fun renderState() {
        val caps = controller.capabilities
        statusText.text =
            "multi=${caps.supportsMultiSurface}  sheet=${caps.supportsSheet}  pip=${caps.supportsPip}  badge=${caps.supportsAppBadge}\n" +
                "accessory=${caps.supportsAccessoryMode}  flyout=${caps.supportsAnchoredFlyout}  dialogs=${controller.host.activeDialogCount()}\n" +
                "badgeLabel=${controller.host.lastBadgeLabel ?: "(none)"} (count=${controller.host.lastBadgeCount})  veto=${controller.vetoCloseRequests}\n" +
                "lastOp=${controller.lastOperation}" +
                (controller.lastError?.let { "\nerror=$it" } ?: "")

        displaysText.text = controller.displays.joinToString("\n") { d ->
            "display #${d.displayId}${if (d.isPrimary) " [primary]" else ""} " +
                "${d.boundsWidth.roundToInt()}x${d.boundsHeight.roundToInt()}dp " +
                "work=${d.workWidth.roundToInt()}x${d.workHeight.roundToInt()}dp @${d.scaleFactor}x"
        }.ifEmpty { "(no displays)" }

        val selectedId = controller.selectedSurface?.id
        surfacesText.text = controller.surfaces.joinToString("\n") { s ->
            val mark = if (s.id == selectedId) "* " else "  "
            "$mark#${s.id} [${s.role.name}] key=${s.key} title=\"${s.title}\" state=${s.state.name} " +
                "${s.bounds.width.roundToInt()}x${s.bounds.height.roundToInt()}" +
                if (s.closePending) " [CLOSE_PENDING]" else ""
        }.ifEmpty { "(no open surfaces)" }

        logText.text = controller.events.joinToString("\n") { ev ->
            "#${ev.sequence} [${ev.action}] ${ev.status}: ${ev.detail}"
        }.ifEmpty { "(no events)" }
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt().coerceAtLeast(1)

    companion object {
        const val TAG_ROOT = "app_scene_root"
        const val TAG_HEADING = "app_scene_heading"
        const val TAG_STATUS = "app_scene_status"
        const val TAG_DISPLAYS = "app_scene_displays"
        const val TAG_SURFACES = "app_scene_surfaces"
        const val TAG_BADGE_INPUT = "app_scene_badge_input"
        const val TAG_TITLE_INPUT = "app_scene_title_input"
        const val TAG_VETO_CHECK = "app_scene_veto_check"
        const val TAG_LOG = "app_scene_log"

        private const val DEFAULT_SURFACE_TITLE = "Updated AppScene Surface"
        private const val KEY_VETO = "nv.app_scene.veto"
        private const val KEY_DRAFT_BADGE = "nv.app_scene.draft_badge"
        private const val KEY_DRAFT_TITLE = "nv.app_scene.draft_title"
    }
}
