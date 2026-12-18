package io.github.nativeview.appscene.showcase

import android.app.Activity
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.widget.CheckBox
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import io.github.nativeview.appscene.AndroidAppSceneHost
import io.github.nativeview.hybrid.AppPresence
import io.github.nativeview.hybrid.NvAppSceneSurfacePolicy
import io.github.nativeview.hybrid.SceneState
import io.github.nativeview.showcase.ShowcaseTheme
import io.github.nativeview.showcase.ShowcaseViews
import kotlin.math.roundToInt

/**
 * Standalone zero-AndroidX Android showcase Activity driving [io.github.nativeview.appscene.AndroidAppSceneHost].
 */
class ShowcaseActivity : Activity() {
    lateinit var controller: ShowcaseController
        private set

    internal lateinit var palette: ShowcaseTheme
        private set

    private lateinit var ui: ShowcaseViews

    var launchedSurfaceId: Int? = null
        private set
    var launchedSurfaceKey: String? = null
        private set
    var launchedSurfaceTitle: String? = null
        private set

    private lateinit var badgeInput: EditText
    private lateinit var titleInput: EditText
    private lateinit var vetoCheck: CheckBox
    private lateinit var statusText: TextView
    private lateinit var displaysText: TextView
    private lateinit var surfacesText: TextView
    private lateinit var surfacesListContainer: LinearLayout
    private lateinit var logText: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = ShowcaseViews(this)
        palette = ui.theme

        val extraId = try {
            intent?.getIntExtra(AndroidAppSceneHost.EXTRA_NV_SURFACE_ID, 0) ?: 0
        } catch (_: RuntimeException) {
            0
        }
        val extraKey = try {
            intent?.getStringExtra(AndroidAppSceneHost.EXTRA_NV_SURFACE_KEY)?.takeIf { it.isNotEmpty() }
        } catch (_: RuntimeException) {
            null
        }
        val extraTitle = try {
            intent?.getStringExtra(AndroidAppSceneHost.EXTRA_NV_SURFACE_TITLE)?.takeIf { it.isNotEmpty() }
        } catch (_: RuntimeException) {
            null
        }
        if (extraId > 0) {
            launchedSurfaceId = extraId
            launchedSurfaceKey = extraKey
            launchedSurfaceTitle = extraTitle
            title = extraTitle ?: "Secondary #$extraId"
        }

        controller = ShowcaseController(context = applicationContext, activity = this)
        savedInstanceState?.let { state ->
            controller.vetoCloseRequests = state.getBoolean(KEY_VETO, false)
        }

        val initialBadge = savedInstanceState?.getString(KEY_DRAFT_BADGE) ?: "3"
        val initialTitle = savedInstanceState?.getString(KEY_DRAFT_TITLE)
            ?: launchedSurfaceTitle
            ?: DEFAULT_SURFACE_TITLE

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

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        controller.refreshCapabilitiesAndDisplays()
        renderState()
    }

    override fun onMultiWindowModeChanged(isInMultiWindowMode: Boolean, newConfig: Configuration) {
        super.onMultiWindowModeChanged(isInMultiWindowMode, newConfig)
        controller.refreshCapabilitiesAndDisplays()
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
                text = launchedSurfaceId?.let { sid ->
                    val label = launchedSurfaceTitle ?: "Secondary #$sid"
                    "NV App Scene Secondary — $label (#$sid)"
                } ?: "NV App Scene Showcase"
                textSize = 20f
                setTextColor(palette.primaryText)
                setTypeface(null, Typeface.BOLD)
            },
        )
        launchedSurfaceId?.let { sid ->
            val keyLabel = launchedSurfaceKey ?: "secondary"
            val titleLabel = launchedSurfaceTitle ?: "Secondary #$sid"
            val bannerCard = ui.card("Adjacent Secondary Surface Identity")
            bannerCard.addView(
                TextView(this).apply {
                    contentDescription = TAG_SECONDARY_BANNER
                    text = "surfaceId=#$sid  key=\"$keyLabel\"  title=\"$titleLabel\""
                    textSize = 12f
                    setTextColor(palette.primaryText)
                    typeface = Typeface.MONOSPACE
                },
            )
            column.addView(bannerCard)
        }
        column.addView(
            TextView(this).apply {
                text = "AndroidAppSceneHost · Policy caps: key=${NvAppSceneSurfacePolicy.MAX_SURFACE_KEY_BYTES}B, " +
                    "title=${NvAppSceneSurfacePolicy.MAX_WINDOW_TITLE_BYTES}B, " +
                    "badge=${NvAppSceneSurfacePolicy.MAX_APP_BADGE_BYTES}B"
                textSize = 12f
                setTextColor(palette.secondaryText)
                setPadding(0, ui.dp(4), 0, ui.dp(12))
            },
        )

        val statusCard = ui.card("Capabilities & Displays")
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
            setPadding(0, ui.dp(6), 0, ui.dp(4))
        }
        statusCard.addView(statusText)
        statusCard.addView(displaysText)
        statusCard.addView(
            ui.actionRow(
                listOf(
                    "Refresh Caps & Displays" to { controller.refreshCapabilitiesAndDisplays() },
                ),
            ),
        )
        column.addView(statusCard)

        val badgeCard = ui.card("App Badge & Presence")
        badgeInput = ui.input(TAG_BADGE_INPUT, initialBadge, "Badge label")
        badgeCard.addView(badgeInput)
        badgeCard.addView(
            ui.actionRow(
                listOf(
                    "Set Badge" to { controller.setAppBadge(badgeInput.text.toString()) },
                    "Clear Badge" to { controller.setAppBadge(null) },
                ),
            ),
        )
        badgeCard.addView(
            ui.actionRow(
                listOf(
                    "Standard" to { controller.setAppPresence(AppPresence.Standard) },
                    "Accessory" to { controller.setAppPresence(AppPresence.Accessory) },
                    "Adaptive" to { controller.setAppPresence(AppPresence.Adaptive) },
                ),
            ),
        )
        column.addView(badgeCard)

        val surfaceCard = ui.card("Surfaces (Primary, Secondary, Sheet, PiP)")
        surfaceCard.addView(
            ui.actionRow(
                listOf(
                    "Open Primary" to { controller.openPrimary() },
                    "Open Secondary" to { controller.openSecondary() },
                ),
            ),
        )
        surfaceCard.addView(
            ui.actionRow(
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
            setPadding(0, ui.dp(4), 0, ui.dp(4))
        }
        surfaceCard.addView(surfacesText)
        surfacesListContainer = LinearLayout(this).apply {
            contentDescription = TAG_SURFACE_LIST
            orientation = LinearLayout.VERTICAL
        }
        surfaceCard.addView(surfacesListContainer)
        column.addView(surfaceCard)

        val controlCard = ui.card("Selected Surface Controls")
        titleInput = ui.input(TAG_TITLE_INPUT, initialTitle, "Surface title")
        controlCard.addView(titleInput)
        controlCard.addView(
            ui.actionRow(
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
            ui.actionRow(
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
            ui.actionRow(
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

        val probeCard = ui.card("Policy Validation Probes (expect INVALID_ARG)")
        probeCard.addView(
            ui.actionRow(
                listOf(
                    "Run All ${ValidationProbe.entries.size} Probes" to { controller.runAllValidationProbes() },
                ),
            ),
        )
        for (chunk in ValidationProbe.entries.chunked(3)) {
            probeCard.addView(
                ui.actionRow(
                    chunk.map { probe ->
                        probe.label to { controller.runValidationProbe(probe) }
                    },
                ),
            )
        }
        column.addView(probeCard)

        val logCard = ui.card("Event & Operation Log")
        logCard.addView(ui.button("Clear Log") { controller.clearLog() })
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

        surfacesListContainer.removeAllViews()
        for (s in controller.surfaces) {
            val isSelected = s.id == selectedId
            val prefix = if (isSelected) "* " else ""
            val rowBtn = ui.button("$prefix#${s.id} [${s.role.name}] ${s.title}") {
                controller.selectedSurfaceId = s.id
                titleInput.setText(s.title)
                renderState()
            }.apply {
                contentDescription = "$TAG_SURFACE_ROW_PREFIX${s.id}"
                typeface = Typeface.create(Typeface.MONOSPACE, if (isSelected) Typeface.BOLD else Typeface.NORMAL)
                background = GradientDrawable().apply {
                    cornerRadius = ui.dp(6).toFloat()
                    setColor(palette.buttonBg)
                    setStroke(ui.dp(if (isSelected) 2 else 1), if (isSelected) palette.primaryText else palette.cardBorder)
                }
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                ).apply {
                    topMargin = ui.dp(4)
                }
            }
            surfacesListContainer.addView(rowBtn)
        }

        logText.text = controller.events.joinToString("\n") { ev ->
            "#${ev.sequence} [${ev.action}] ${ev.status}: ${ev.detail}"
        }.ifEmpty { "(no events)" }
    }

    companion object {
        const val TAG_ROOT = "app_scene_root"
        const val TAG_HEADING = "app_scene_heading"
        const val TAG_SECONDARY_BANNER = "app_scene_secondary_banner"
        const val TAG_STATUS = "app_scene_status"
        const val TAG_DISPLAYS = "app_scene_displays"
        const val TAG_SURFACES = "app_scene_surfaces"
        const val TAG_SURFACE_LIST = "app_scene_surface_list"
        const val TAG_SURFACE_ROW_PREFIX = "surface_row:"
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
