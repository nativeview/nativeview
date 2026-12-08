package io.github.nativeview.tv.showcase

import android.app.Activity
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import io.github.nativeview.tv.NvTvKeyMapper
import io.github.nativeview.tv.NvTvOverscanInsets
import java.util.Locale

/**
 * Standalone zero-AndroidX Android TV (`LEANBACK_LAUNCHER`) showcase Activity routing hardware
 * D-Pad, remote, and gamepad [KeyEvent]s through [io.github.nativeview.tv.NvTvInputBridge].
 */
class ShowcaseActivity : Activity() {
    lateinit var model: TvShowcaseModel
        private set

    private lateinit var rootFrame: LinearLayout
    private lateinit var statusText: TextView
    private lateinit var overscanBadge: TextView
    private lateinit var shelvesContainer: LinearLayout
    private lateinit var modalPanel: LinearLayout
    private lateinit var modalTitle: TextView
    private lateinit var modalButtonsRow: LinearLayout
    private lateinit var logText: TextView

    private val tileViews = ArrayList<List<TextView>>()
    private val modalButtonViews = ArrayList<TextView>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        model = TvShowcaseModel()
        savedInstanceState?.let { state ->
            model.restoreState(
                shelf = state.getInt(KEY_SHELF, 0),
                column = state.getInt(KEY_COLUMN, 0),
                modalOpen = state.getBoolean(KEY_MODAL_OPEN, false),
                modalButtonIndex = state.getInt(KEY_MODAL_BTN, 0),
                isPlaying = state.getBoolean(KEY_PLAYING, false),
                showOverscanGuides = state.getBoolean(KEY_OVERSCAN, true),
            )
        }
        setContentView(buildUi())
        renderState()
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        val timestampUs = event.eventTime * 1000L
        if (model.handleKeyDown(keyCode = keyCode, repeatCount = event.repeatCount, timestampUs = timestampUs)) {
            renderState()
            return true
        }
        return super.onKeyDown(keyCode, event)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putInt(KEY_SHELF, model.activeShelf)
        outState.putInt(KEY_COLUMN, model.activeColumn)
        outState.putBoolean(KEY_MODAL_OPEN, model.modalOpen)
        outState.putInt(KEY_MODAL_BTN, model.modalButtonIndex)
        outState.putBoolean(KEY_PLAYING, model.isPlaying)
        outState.putBoolean(KEY_OVERSCAN, model.showOverscanGuides)
    }

    private fun buildUi(): View {
        val scroll = ScrollView(this).apply {
            setBackgroundColor(Color.parseColor("#0D111A"))
        }
        rootFrame = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
        }
        scroll.addView(
            rootFrame,
            ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
        )

        rootFrame.addView(
            TextView(this).apply {
                text = "NV Android TV Showcase (Leanback D-Pad & NV0V Wire)"
                textSize = 20f
                setTextColor(Color.parseColor("#F5F7FC"))
                setTypeface(null, Typeface.BOLD)
            },
        )
        overscanBadge = TextView(this).apply {
            contentDescription = TAG_OVERSCAN_BADGE
            textSize = 12f
            setTextColor(Color.parseColor("#93C5FD"))
            setPadding(0, dp(4), 0, dp(8))
        }
        rootFrame.addView(overscanBadge)

        statusText = TextView(this).apply {
            contentDescription = TAG_STATUS
            textSize = 13f
            typeface = Typeface.MONOSPACE
            setTextColor(Color.parseColor("#E2E8F0"))
            setPadding(dp(12), dp(10), dp(12), dp(10))
            background = roundedBox("#182032", "#334155")
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply {
                bottomMargin = dp(12)
            }
        }
        rootFrame.addView(statusText)

        // Interactive remote-control pad for touch/emulator verification alongside hardware KeyEvents.
        val remoteRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, 0, 0, dp(10))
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
                    textSize = 11f
                    isAllCaps = false
                    layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                        marginEnd = dp(3)
                    }
                    setOnClickListener {
                        model.handleKeyDown(keyCode = code, timestampUs = System.nanoTime() / 1000L)
                        renderState()
                    }
                },
            )
        }
        rootFrame.addView(remoteRow)

        modalPanel = LinearLayout(this).apply {
            contentDescription = TAG_MODAL_PANEL
            orientation = LinearLayout.VERTICAL
            val pad = dp(12)
            setPadding(pad, pad, pad, pad)
            background = roundedBox("#1E293B", "#38BDF8")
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
        for (btn in ModalButton.entries) {
            val view = TextView(this).apply {
                text = btn.label
                textSize = 13f
                setPadding(dp(12), dp(8), dp(12), dp(8))
                layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                    marginEnd = dp(6)
                }
            }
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
                    setTextColor(Color.parseColor("#CBD5E1"))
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
            for ((cIdx, tile) in shelf.tiles.withIndex()) {
                val card = TextView(this).apply {
                    contentDescription = "tile:${tile.nodeId}"
                    text = "${tile.title}\n${tile.subtitle}"
                    textSize = 13f
                    setPadding(dp(10), dp(12), dp(10), dp(12))
                    isFocusable = true
                    layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                        marginEnd = dp(8)
                    }
                    setOnClickListener {
                        model.selectTile(sIdx, cIdx)
                        renderState()
                    }
                }
                rowTiles.add(card)
                row.addView(card)
            }
            tileViews.add(rowTiles)
            shelvesContainer.addView(row)
        }
        rootFrame.addView(shelvesContainer)

        logText = TextView(this).apply {
            contentDescription = TAG_LOG
            textSize = 12f
            typeface = Typeface.MONOSPACE
            setTextColor(Color.parseColor("#94A3B8"))
            setPadding(dp(10), dp(10), dp(10), dp(10))
            background = roundedBox("#111827", "#1F2937")
        }
        rootFrame.addView(logText)

        return scroll
    }

    fun renderState() {
        val dm = resources.displayMetrics
        val widthDp = dm.widthPixels / dm.density
        val heightDp = dm.heightPixels / dm.density
        val overscan = model.overscanForViewport(widthDp, heightDp)
        val padH = if (model.showOverscanGuides) dp(overscan.leftDp.toInt().coerceAtLeast(16)) else dp(12)
        val padV = if (model.showOverscanGuides) dp(overscan.topDp.toInt().coerceAtLeast(12)) else dp(12)
        rootFrame.setPadding(padH, padV, padH, padV)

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
            btnView.setTextColor(if (focused) Color.parseColor("#0F172A") else Color.parseColor("#E2E8F0"))
            btnView.background = roundedBox(
                fillHex = if (focused) "#38BDF8" else "#334155",
                strokeHex = if (focused) "#E0F2FE" else "#475569",
            )
        }

        for ((sIdx, shelf) in model.shelves.withIndex()) {
            for ((cIdx, item) in shelf.tiles.withIndex()) {
                val card = tileViews[sIdx][cIdx]
                val focused = !model.modalOpen && sIdx == model.activeShelf && cIdx == model.activeColumn
                val saved = item.nodeId in model.bookmarkedNodeIds
                card.text = "${item.title}\n${item.subtitle}${if (saved) " [★]" else ""}"
                card.setTextColor(if (focused) Color.WHITE else Color.parseColor("#CBD5E1"))
                card.background = roundedBox(
                    fillHex = if (focused) "#1D4ED8" else "#1E293B",
                    strokeHex = if (focused) "#93C5FD" else "#334155",
                )
            }
        }

        logText.text = model.events.joinToString("\n") { ev ->
            "#${ev.sequence} [${ev.action.name}] key=${ev.keyCode} (${ev.wireBytes}B NV0V): ${ev.note}"
        }.ifEmpty { "(press D-Pad, Enter/A, Back/B, Play/Pause, Menu, or Channel +/-)" }
    }

    private fun roundedBox(fillHex: String, strokeHex: String): GradientDrawable =
        GradientDrawable().apply {
            cornerRadius = dp(8).toFloat()
            setColor(Color.parseColor(fillHex))
            setStroke(dp(2), Color.parseColor(strokeHex))
        }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt().coerceAtLeast(1)

    companion object {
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
    }
}
