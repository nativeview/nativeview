package io.github.nativeview.tv.showcase

import android.app.Activity
import android.graphics.Color
import android.graphics.Rect
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import io.github.nativeview.tv.NvTvAction
import io.github.nativeview.tv.NvTvKeyMapper
import io.github.nativeview.tv.NvTvOverscanInsets
import java.util.Locale
import kotlin.math.roundToInt

/**
 * Standalone zero-AndroidX Android TV (`LEANBACK_LAUNCHER`) showcase Activity routing hardware
 * D-Pad, remote, and gamepad [KeyEvent]s through [io.github.nativeview.tv.NvTvInputBridge].
 */
class ShowcaseActivity : Activity() {
    lateinit var model: TvShowcaseModel
        private set

    private lateinit var scrollView: ScrollView
    private lateinit var rootFrame: LinearLayout
    private lateinit var statusText: TextView
    private lateinit var overscanBadge: TextView
    private lateinit var shelvesContainer: LinearLayout
    private lateinit var modalPanel: LinearLayout
    private lateinit var modalTitle: TextView
    private lateinit var modalButtonsRow: LinearLayout
    private lateinit var logText: TextView

    private val shelfRowViews = ArrayList<LinearLayout>()
    private val tileViews = ArrayList<List<TextView>>()
    private val tileDrawables = ArrayList<List<GradientDrawable>>()
    private val modalButtonViews = ArrayList<TextView>()
    private val modalButtonDrawables = ArrayList<GradientDrawable>()

    private val handledDownKeys = HashSet<Int>()
    private var lastScrolledShelf: Int = -1
    private var strokeWidthPx: Int = 2

    private var backCallback: Any? = null
    internal var isBackCallbackRegistered: Boolean = false
        private set

    internal fun invokeRegisteredBackCallbackForTest(): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || !isBackCallbackRegistered) {
            return false
        }
        val cb = backCallback as? OnBackInvokedCallback ?: return false
        cb.onBackInvoked()
        return true
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        strokeWidthPx = dp(2)
        model = TvShowcaseModel()
        savedInstanceState?.let { state ->
            model.restoreState(
                shelf = state.getInt(KEY_SHELF, 0),
                column = state.getInt(KEY_COLUMN, 0),
                modalOpen = state.getBoolean(KEY_MODAL_OPEN, false),
                modalButtonIndex = state.getInt(KEY_MODAL_BTN, 0),
                isPlaying = state.getBoolean(KEY_PLAYING, false),
                showOverscanGuides = state.getBoolean(KEY_OVERSCAN, true),
                bookmarkedNodeIds = state.getIntArray(KEY_BOOKMARKED),
                rememberedColumns = state.getIntArray(KEY_REMEMBERED_COLS),
            )
        }
        setContentView(buildUi())
        renderState()
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        when (event.action) {
            KeyEvent.ACTION_DOWN -> {
                if (event.repeatCount > 0 &&
                    event.keyCode in handledDownKeys &&
                    NvTvKeyMapper.mapKeyCode(event.keyCode) == NvTvAction.BACK
                ) {
                    return true
                }
                val timestampUs = if (event.eventTime > 0L) {
                    event.eventTime * 1000L
                } else {
                    SystemClock.uptimeMillis() * 1000L
                }
                if (model.handleKeyDown(
                        keyCode = event.keyCode,
                        repeatCount = event.repeatCount,
                        timestampUs = timestampUs,
                    )
                ) {
                    handledDownKeys.add(event.keyCode)
                    renderState()
                    return true
                }
                handledDownKeys.remove(event.keyCode)
            }
            KeyEvent.ACTION_UP -> {
                if (handledDownKeys.remove(event.keyCode)) {
                    return true
                }
            }
        }
        return super.dispatchKeyEvent(event)
    }

    override fun onPause() {
        handledDownKeys.clear()
        super.onPause()
    }

    override fun onDestroy() {
        unregisterPredictiveBackCallback(force = true)
        super.onDestroy()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putInt(KEY_SHELF, model.activeShelf)
        outState.putInt(KEY_COLUMN, model.activeColumn)
        outState.putBoolean(KEY_MODAL_OPEN, model.modalOpen)
        outState.putInt(KEY_MODAL_BTN, model.modalButtonIndex)
        outState.putBoolean(KEY_PLAYING, model.isPlaying)
        outState.putBoolean(KEY_OVERSCAN, model.showOverscanGuides)
        outState.putIntArray(KEY_BOOKMARKED, model.bookmarkedNodeIds.toIntArray())
        outState.putIntArray(KEY_REMEMBERED_COLS, model.rememberedColumn.copyOf())
    }

    private fun buildUi(): View {
        scrollView = ScrollView(this).apply {
            setBackgroundColor(COLOR_CANVAS)
            isFocusable = false
            isFocusableInTouchMode = false
        }
        rootFrame = LinearLayout(this).apply {
            contentDescription = TAG_ROOT_FRAME
            orientation = LinearLayout.VERTICAL
        }
        scrollView.addView(
            rootFrame,
            ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
        )

        rootFrame.addView(
            TextView(this).apply {
                text = "NV Android TV Showcase (Leanback D-Pad & NV0V Wire)"
                textSize = 20f
                setTextColor(COLOR_TITLE)
                setTypeface(null, Typeface.BOLD)
            },
        )
        overscanBadge = TextView(this).apply {
            contentDescription = TAG_OVERSCAN_BADGE
            textSize = 12f
            setTextColor(COLOR_ACCENT_LIGHT)
            setPadding(0, dp(4), 0, dp(8))
        }
        rootFrame.addView(overscanBadge)

        statusText = TextView(this).apply {
            contentDescription = TAG_STATUS
            textSize = 13f
            typeface = Typeface.MONOSPACE
            setTextColor(COLOR_TEXT_PRIMARY)
            setPadding(dp(12), dp(10), dp(12), dp(10))
            background = roundedBox(COLOR_STATUS_FILL, COLOR_BORDER_MUTED)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply {
                bottomMargin = dp(12)
            }
        }
        rootFrame.addView(statusText)

        // Interactive remote-control pad for touch/emulator verification alongside hardware KeyEvents.
        val remoteScroll = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            isFocusable = false
            isFocusableInTouchMode = false
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply {
                bottomMargin = dp(10)
            }
        }
        val remoteRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            isFocusable = false
            isFocusableInTouchMode = false
        }
        val remoteKeys = listOf(
            "Up" to NvTvKeyMapper.KEYCODE_DPAD_UP,
            "Down" to NvTvKeyMapper.KEYCODE_DPAD_DOWN,
            "Left" to NvTvKeyMapper.KEYCODE_DPAD_LEFT,
            "Right" to NvTvKeyMapper.KEYCODE_DPAD_RIGHT,
            "Select" to NvTvKeyMapper.KEYCODE_DPAD_CENTER,
            "Back" to NvTvKeyMapper.KEYCODE_BACK,
            "Play" to NvTvKeyMapper.KEYCODE_MEDIA_PLAY_PAUSE,
            "Menu" to NvTvKeyMapper.KEYCODE_MENU,
        )
        for ((label, code) in remoteKeys) {
            remoteRow.addView(
                Button(this).apply {
                    text = label
                    contentDescription = "btn:$label"
                    textSize = 12f
                    isAllCaps = false
                    isFocusable = false
                    isFocusableInTouchMode = false
                    minWidth = 0
                    minimumWidth = 0
                    minHeight = 0
                    minimumHeight = 0
                    setTextColor(COLOR_REMOTE_TEXT)
                    setPadding(dp(12), dp(8), dp(12), dp(8))
                    background = roundedBox(COLOR_TILE_IDLE_FILL, COLOR_MODAL_IDLE_STROKE)
                    layoutParams = LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                    ).apply {
                        marginEnd = dp(6)
                    }
                    setOnClickListener {
                        if (model.handleKeyDown(
                                keyCode = code,
                                timestampUs = SystemClock.uptimeMillis() * 1000L,
                            )
                        ) {
                            renderState()
                        }
                    }
                },
            )
        }
        remoteScroll.addView(
            remoteRow,
            ViewGroup.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT),
        )
        rootFrame.addView(remoteScroll)

        modalPanel = LinearLayout(this).apply {
            contentDescription = TAG_MODAL_PANEL
            orientation = LinearLayout.VERTICAL
            val pad = dp(12)
            setPadding(pad, pad, pad, pad)
            background = roundedBox(COLOR_TILE_IDLE_FILL, COLOR_MODAL_ACCENT)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply {
                bottomMargin = dp(12)
            }
        }
        modalTitle = TextView(this).apply {
            contentDescription = TAG_MODAL_TITLE
            textSize = 15f
            setTextColor(Color.WHITE)
            setTypeface(null, Typeface.BOLD)
            setPadding(0, 0, 0, dp(8))
        }
        modalButtonsRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
        }
        for ((idx, btn) in ModalButton.entries.withIndex()) {
            val drawable = roundedBox(COLOR_BORDER_MUTED, COLOR_MODAL_IDLE_STROKE)
            val view = TextView(this).apply {
                text = btn.label
                contentDescription = "modal_btn:${btn.name.lowercase(Locale.US)}"
                textSize = 13f
                isFocusable = false
                isFocusableInTouchMode = false
                setPadding(dp(12), dp(8), dp(12), dp(8))
                background = drawable
                layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                    marginEnd = dp(6)
                }
                setOnClickListener {
                    if (model.activateModalButton(idx, timestampUs = SystemClock.uptimeMillis() * 1000L)) {
                        renderState()
                    }
                }
            }
            modalButtonDrawables.add(drawable)
            modalButtonViews.add(view)
            modalButtonsRow.addView(view)
        }
        modalPanel.addView(modalTitle)
        modalPanel.addView(modalButtonsRow)
        rootFrame.addView(modalPanel)

        shelvesContainer = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
        }
        for ((sIdx, shelf) in model.shelves.withIndex()) {
            shelvesContainer.addView(
                TextView(this).apply {
                    text = shelf.title
                    textSize = 15f
                    setTextColor(COLOR_TEXT_SECONDARY)
                    setTypeface(null, Typeface.BOLD)
                    setPadding(0, dp(4), 0, dp(6))
                },
            )
            val row = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                ).apply {
                    bottomMargin = dp(10)
                }
            }
            val rowTiles = ArrayList<TextView>()
            val rowDrawables = ArrayList<GradientDrawable>()
            for ((cIdx, tile) in shelf.tiles.withIndex()) {
                val drawable = roundedBox(COLOR_TILE_IDLE_FILL, COLOR_BORDER_MUTED)
                val card = TextView(this).apply {
                    contentDescription = "tile:${tile.nodeId}"
                    text = "${tile.title}\n${tile.subtitle}"
                    textSize = 13f
                    setPadding(dp(10), dp(12), dp(10), dp(12))
                    isFocusable = false
                    isFocusableInTouchMode = false
                    background = drawable
                    layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                        marginEnd = dp(8)
                    }
                    setOnClickListener {
                        model.selectTile(sIdx, cIdx)
                        renderState()
                    }
                }
                rowDrawables.add(drawable)
                rowTiles.add(card)
                row.addView(card)
            }
            shelfRowViews.add(row)
            tileDrawables.add(rowDrawables)
            tileViews.add(rowTiles)
            shelvesContainer.addView(row)
        }
        rootFrame.addView(shelvesContainer)

        logText = TextView(this).apply {
            contentDescription = TAG_LOG
            textSize = 12f
            typeface = Typeface.MONOSPACE
            setTextColor(COLOR_LOG_TEXT)
            setPadding(dp(10), dp(10), dp(10), dp(10))
            background = roundedBox(COLOR_LOG_FILL, COLOR_LOG_STROKE)
        }
        rootFrame.addView(logText)

        return scrollView
    }

    fun renderState() {
        val dm = resources.displayMetrics
        val safeDensity = if (dm.density.isFinite() && dm.density > 0f) dm.density else 1f
        val widthDp = dm.widthPixels / safeDensity
        val heightDp = dm.heightPixels / safeDensity
        val overscan = model.overscanForViewportPx(dm.widthPixels, dm.heightPixels, safeDensity)
        val padLeft = if (model.showOverscanGuides) dp(overscan.leftDp.roundToInt().coerceAtLeast(16)) else dp(12)
        val padTop = if (model.showOverscanGuides) dp(overscan.topDp.roundToInt().coerceAtLeast(12)) else dp(12)
        val padRight = if (model.showOverscanGuides) dp(overscan.rightDp.roundToInt().coerceAtLeast(16)) else dp(12)
        val padBottom = if (model.showOverscanGuides) dp(overscan.bottomDp.roundToInt().coerceAtLeast(12)) else dp(12)
        rootFrame.setPadding(padLeft, padTop, padRight, padBottom)

        val std = NvTvOverscanInsets.STANDARD_1080P
        overscanBadge.text = String.format(
            Locale.US,
            "Overscan Guides=%s · viewport=%.0fx%.0fdp (safe %.0fx%.0fdp) · 1080p std=%.0f/%.0fdp",
            if (model.showOverscanGuides) "ON" else "OFF",
            widthDp,
            heightDp,
            overscan.safeWidthDp(widthDp),
            overscan.safeHeightDp(heightDp),
            std.leftDp,
            std.topDp,
        )

        val tile = model.focusedTile
        statusText.text =
            "focus=${tile.title} (node=${tile.nodeId})  shelf=${model.activeShelf}  col=${model.activeColumn}\n" +
                "modal=${model.modalOpen}  playing=${model.isPlaying}  watchlist=${model.bookmarkedNodeIds.size}  " +
                "wire=${model.lastWireBytes}B  throttled=${model.throttledCount}\n" +
                "last=${model.lastSummary}"

        modalPanel.visibility = if (model.modalOpen) View.VISIBLE else View.GONE
        modalTitle.text = "Modal Focus Trap — ${tile.title} (${tile.subtitle})"
        for ((idx, btnView) in modalButtonViews.withIndex()) {
            val focused = model.modalOpen && idx == model.modalButtonIndex
            btnView.setTextColor(if (focused) COLOR_MODAL_FOCUS_TEXT else COLOR_TEXT_PRIMARY)
            applyBoxColors(
                drawable = modalButtonDrawables[idx],
                fillColor = if (focused) COLOR_MODAL_ACCENT else COLOR_BORDER_MUTED,
                strokeColor = if (focused) COLOR_MODAL_FOCUS_STROKE else COLOR_MODAL_IDLE_STROKE,
            )
        }

        for ((sIdx, shelf) in model.shelves.withIndex()) {
            for ((cIdx, item) in shelf.tiles.withIndex()) {
                val card = tileViews[sIdx][cIdx]
                val focused = !model.modalOpen && sIdx == model.activeShelf && cIdx == model.activeColumn
                val saved = item.nodeId in model.bookmarkedNodeIds
                card.text = "${item.title}\n${item.subtitle}${if (saved) " [★]" else ""}"
                card.setTextColor(if (focused) Color.WHITE else COLOR_TEXT_SECONDARY)
                applyBoxColors(
                    drawable = tileDrawables[sIdx][cIdx],
                    fillColor = if (focused) COLOR_TILE_FOCUS_FILL else COLOR_TILE_IDLE_FILL,
                    strokeColor = if (focused) COLOR_ACCENT_LIGHT else COLOR_BORDER_MUTED,
                )
            }
        }

        if (!model.modalOpen && model.activeShelf != lastScrolledShelf) {
            lastScrolledShelf = model.activeShelf
            val targetRow = shelfRowViews.getOrNull(model.activeShelf)
            if (targetRow != null) {
                scrollView.post {
                    targetRow.requestRectangleOnScreen(
                        Rect(0, 0, targetRow.width, targetRow.height),
                        false,
                    )
                }
            }
        }

        logText.text = model.events.joinToString("\n") { ev ->
            "#${ev.sequence} [${ev.action.name}] key=${ev.keyCode} (${ev.wireBytes}B NV0V): ${ev.note}"
        }.ifEmpty { "(press D-Pad, Enter/A, Back/B, Play/Pause, Menu, or Channel +/-)" }

        syncPredictiveBackCallback()
    }

    private fun syncPredictiveBackCallback() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        val shouldIntercept = model.shouldInterceptBack()
        if (shouldIntercept && !isBackCallbackRegistered) {
            val cb = (backCallback as? OnBackInvokedCallback) ?: OnBackInvokedCallback {
                if (model.handleKeyDown(
                        keyCode = KeyEvent.KEYCODE_BACK,
                        timestampUs = SystemClock.uptimeMillis() * 1000L,
                    )
                ) {
                    renderState()
                }
            }.also { backCallback = it }
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                cb,
            )
            isBackCallbackRegistered = true
        } else if (!shouldIntercept && isBackCallbackRegistered) {
            unregisterPredictiveBackCallback(force = false)
        }
    }

    private fun unregisterPredictiveBackCallback(force: Boolean) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        val cb = backCallback as? OnBackInvokedCallback ?: return
        if (force || isBackCallbackRegistered) {
            onBackInvokedDispatcher.unregisterOnBackInvokedCallback(cb)
            isBackCallbackRegistered = false
        }
    }

    private fun roundedBox(fillColor: Int, strokeColor: Int): GradientDrawable =
        GradientDrawable().apply {
            cornerRadius = dp(8).toFloat()
            applyBoxColors(this, fillColor, strokeColor)
        }

    private fun applyBoxColors(drawable: GradientDrawable, fillColor: Int, strokeColor: Int) {
        drawable.setColor(fillColor)
        drawable.setStroke(strokeWidthPx, strokeColor)
    }

    internal fun dp(value: Int): Int {
        if (value == 0) return 0
        val scaled = (value * resources.displayMetrics.density).roundToInt()
        return if (value > 0) scaled.coerceAtLeast(1) else scaled
    }

    companion object {
        const val TAG_ROOT_FRAME = "tv_root_frame"
        const val TAG_STATUS = "tv_status"
        const val TAG_OVERSCAN_BADGE = "tv_overscan_badge"
        const val TAG_MODAL_PANEL = "tv_modal_panel"
        const val TAG_MODAL_TITLE = "tv_modal_title"
        const val TAG_LOG = "tv_log"

        private const val KEY_SHELF = "nv.tv.shelf"
        private const val KEY_COLUMN = "nv.tv.column"
        private const val KEY_MODAL_OPEN = "nv.tv.modal_open"
        private const val KEY_MODAL_BTN = "nv.tv.modal_btn"
        private const val KEY_PLAYING = "nv.tv.playing"
        private const val KEY_OVERSCAN = "nv.tv.overscan"
        private const val KEY_BOOKMARKED = "nv.tv.bookmarked"
        private const val KEY_REMEMBERED_COLS = "nv.tv.remembered_cols"

        private const val COLOR_CANVAS = 0xFF0D111A.toInt()
        private const val COLOR_TITLE = 0xFFF5F7FC.toInt()
        private const val COLOR_ACCENT_LIGHT = 0xFF93C5FD.toInt()
        private const val COLOR_TEXT_PRIMARY = 0xFFE2E8F0.toInt()
        private const val COLOR_TEXT_SECONDARY = 0xFFCBD5E1.toInt()
        private const val COLOR_REMOTE_TEXT = 0xFFF8FAFC.toInt()
        private const val COLOR_STATUS_FILL = 0xFF182032.toInt()
        private const val COLOR_BORDER_MUTED = 0xFF334155.toInt()
        private const val COLOR_TILE_IDLE_FILL = 0xFF1E293B.toInt()
        private const val COLOR_TILE_FOCUS_FILL = 0xFF1D4ED8.toInt()
        private const val COLOR_MODAL_ACCENT = 0xFF38BDF8.toInt()
        private const val COLOR_MODAL_FOCUS_TEXT = 0xFF0F172A.toInt()
        private const val COLOR_MODAL_FOCUS_STROKE = 0xFFE0F2FE.toInt()
        private const val COLOR_MODAL_IDLE_STROKE = 0xFF475569.toInt()
        private const val COLOR_LOG_TEXT = 0xFF94A3B8.toInt()
        private const val COLOR_LOG_FILL = 0xFF111827.toInt()
        private const val COLOR_LOG_STROKE = 0xFF1F2937.toInt()
    }
}
