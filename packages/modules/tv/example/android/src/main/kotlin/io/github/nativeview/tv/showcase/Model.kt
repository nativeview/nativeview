package io.github.nativeview.tv.showcase

import io.github.nativeview.tv.NvTvAction
import io.github.nativeview.tv.NvTvEventRingWire
import io.github.nativeview.tv.NvTvInputBridge
import io.github.nativeview.tv.NvTvKeyEvent
import io.github.nativeview.tv.NvTvKeyMapper
import io.github.nativeview.tv.NvTvOverscanInsets

data class TvTile(
    val nodeId: Int,
    val title: String,
    val subtitle: String,
)

data class TvShelf(
    val title: String,
    val tiles: List<TvTile>,
)

data class TvKeyLogEntry(
    val sequence: Int,
    val action: NvTvAction,
    val keyCode: Int,
    val wireBytes: Int,
    val note: String,
)

enum class ModalButton(val label: String) {
    PLAY("Play / Pause"),
    BOOKMARK("Toggle Watchlist"),
    CLOSE("Close Modal"),
}

/**
 * Spatial focus, modal focus-trap, playback, overscan, and `NV0V` v2 wire verification state
 * driven by [NvTvInputBridge].
 */
class TvShowcaseModel(
    val bridge: NvTvInputBridge = NvTvInputBridge(),
) {
    val shelves: List<TvShelf> = DEFAULT_SHELVES
    val rememberedColumn: IntArray = IntArray(shelves.size) { 0 }

    var activeShelf: Int = 0
        private set
    var activeColumn: Int = 0
        private set
    var modalOpen: Boolean = false
        private set
    var modalButtonIndex: Int = 0
        private set
    var isPlaying: Boolean = false
        private set
    var showOverscanGuides: Boolean = true
        private set
    var lastWireBytes: Int = 0
        private set
    var throttledCount: Int = 0
        private set
    var lastSummary: String = "Ready — use D-Pad, Select/A, Back/B, Play/Pause, Menu, or Channel +/-"
        private set

    private val _bookmarked = LinkedHashSet<Int>()
    private val _events = ArrayDeque<TvKeyLogEntry>()
    private var nextSeq = 1

    val bookmarkedNodeIds: Set<Int>
        get() = _bookmarked

    val events: List<TvKeyLogEntry>
        get() = _events.toList()

    val focusedTile: TvTile
        get() = shelves[activeShelf].tiles[activeColumn]

    fun shouldInterceptBack(): Boolean = modalOpen || activeShelf != 0 || activeColumn != 0

    fun restoreState(
        shelf: Int,
        column: Int,
        modalOpen: Boolean,
        modalButtonIndex: Int,
        isPlaying: Boolean,
        showOverscanGuides: Boolean,
        bookmarkedNodeIds: IntArray? = null,
        rememberedColumns: IntArray? = null,
    ) {
        rememberedColumn.fill(0)
        if (rememberedColumns != null) {
            val count = minOf(rememberedColumns.size, shelves.size)
            for (i in 0 until count) {
                rememberedColumn[i] = rememberedColumns[i].coerceIn(0, shelves[i].tiles.lastIndex)
            }
        }
        this.activeShelf = shelf.coerceIn(0, shelves.lastIndex)
        this.activeColumn = column.coerceIn(0, shelves[this.activeShelf].tiles.lastIndex)
        this.rememberedColumn[this.activeShelf] = this.activeColumn
        this.modalOpen = modalOpen
        this.modalButtonIndex = modalButtonIndex.coerceIn(0, ModalButton.entries.lastIndex)
        this.isPlaying = isPlaying
        this.showOverscanGuides = showOverscanGuides
        _bookmarked.clear()
        if (bookmarkedNodeIds != null) {
            val validIds = shelves.flatMap { it.tiles }.map { it.nodeId }.toHashSet()
            for (id in bookmarkedNodeIds) {
                if (id in validIds) {
                    _bookmarked.add(id)
                }
            }
        }
    }

    /**
     * Routes an Android `KeyEvent` keyCode through [NvTvInputBridge], verifies the `NV0V` v2 wire
     * round-trip via [NvTvEventRingWire], and updates spatial focus / modal trap state.
     *
     * Returns `true` when the key was handled by the TV controller.
     */
    fun handleKeyDown(
        keyCode: Int,
        repeatCount: Int = 0,
        timestampUs: Long = 0L,
    ): Boolean {
        val action = NvTvKeyMapper.mapKeyCode(keyCode) ?: return false
        if (action == NvTvAction.BACK && !shouldInterceptBack()) {
            return false
        }
        val encoded = bridge.encodeKeyDownToRing(
            surfaceId = SURFACE_ID,
            nodeId = focusedTile.nodeId,
            keyCode = keyCode,
            repeatCount = repeatCount,
            timestampUs = timestampUs,
        )
        if (encoded == null) {
            throttledCount += 1
            lastSummary = "Throttled repeat ${action.name} (keyCode=$keyCode)"
            return true
        }
        val decoded: List<NvTvKeyEvent> = NvTvEventRingWire.decode(encoded)
        require(decoded.size == 1 && decoded[0].key == action.keyName) {
            "NV0V v2 wire round-trip mismatch for ${action.keyName}"
        }
        lastWireBytes = encoded.size

        val note = applyAction(action)
        recordLog(action, keyCode, encoded.size, note)
        return true
    }

    fun selectTile(shelfIndex: Int, columnIndex: Int) {
        if (modalOpen) return
        activeShelf = shelfIndex.coerceIn(0, shelves.lastIndex)
        activeColumn = columnIndex.coerceIn(0, shelves[activeShelf].tiles.lastIndex)
        rememberedColumn[activeShelf] = activeColumn
        lastSummary = "Focused ${focusedTile.title}"
    }

    fun activateModalButton(index: Int, timestampUs: Long = 0L): Boolean {
        if (!modalOpen) return false
        modalButtonIndex = index.coerceIn(0, ModalButton.entries.lastIndex)
        return handleKeyDown(
            keyCode = NvTvKeyMapper.KEYCODE_DPAD_CENTER,
            repeatCount = 0,
            timestampUs = timestampUs,
        )
    }

    fun clearLog() {
        _events.clear()
        lastSummary = "Cleared TV event log"
    }

    fun overscanForViewportPx(widthPx: Int, heightPx: Int, density: Float): NvTvOverscanInsets =
        NvTvOverscanInsets.forViewportPx(widthPx, heightPx, density)

    private fun applyAction(action: NvTvAction): String {
        if (modalOpen) {
            return applyModalAction(action)
        }
        return when (action) {
            NvTvAction.DPAD_LEFT -> {
                if (activeColumn > 0) activeColumn -= 1
                rememberedColumn[activeShelf] = activeColumn
                "Focus -> ${focusedTile.title}"
            }
            NvTvAction.DPAD_RIGHT -> {
                if (activeColumn < shelves[activeShelf].tiles.lastIndex) activeColumn += 1
                rememberedColumn[activeShelf] = activeColumn
                "Focus -> ${focusedTile.title}"
            }
            NvTvAction.DPAD_UP, NvTvAction.CHANNEL_UP -> {
                if (activeShelf > 0) {
                    activeShelf -= 1
                    activeColumn = rememberedColumn[activeShelf].coerceIn(0, shelves[activeShelf].tiles.lastIndex)
                }
                "Shelf ${shelves[activeShelf].title} -> ${focusedTile.title}"
            }
            NvTvAction.DPAD_DOWN, NvTvAction.CHANNEL_DOWN -> {
                if (activeShelf < shelves.lastIndex) {
                    activeShelf += 1
                    activeColumn = rememberedColumn[activeShelf].coerceIn(0, shelves[activeShelf].tiles.lastIndex)
                }
                "Shelf ${shelves[activeShelf].title} -> ${focusedTile.title}"
            }
            NvTvAction.SELECT -> {
                modalOpen = true
                modalButtonIndex = 0
                "Opened modal trap for ${focusedTile.title}"
            }
            NvTvAction.BACK -> {
                activeShelf = 0
                activeColumn = 0
                rememberedColumn[0] = 0
                "Returned focus to top shelf (${focusedTile.title})"
            }
            NvTvAction.PLAY_PAUSE -> {
                isPlaying = !isPlaying
                "${if (isPlaying) "Playing" else "Paused"} ${focusedTile.title}"
            }
            NvTvAction.MENU -> {
                showOverscanGuides = !showOverscanGuides
                "Overscan guides: ${if (showOverscanGuides) "ON" else "OFF"}"
            }
        }.also { lastSummary = it }
    }

    private fun applyModalAction(action: NvTvAction): String {
        return when (action) {
            NvTvAction.DPAD_LEFT, NvTvAction.DPAD_UP -> {
                modalButtonIndex = (modalButtonIndex - 1 + ModalButton.entries.size) % ModalButton.entries.size
                "Modal trap focus -> ${ModalButton.entries[modalButtonIndex].label}"
            }
            NvTvAction.DPAD_RIGHT, NvTvAction.DPAD_DOWN -> {
                modalButtonIndex = (modalButtonIndex + 1) % ModalButton.entries.size
                "Modal trap focus -> ${ModalButton.entries[modalButtonIndex].label}"
            }
            NvTvAction.SELECT -> {
                when (ModalButton.entries[modalButtonIndex]) {
                    ModalButton.PLAY -> {
                        isPlaying = !isPlaying
                        "${if (isPlaying) "Playing" else "Paused"} ${focusedTile.title}"
                    }
                    ModalButton.BOOKMARK -> {
                        val id = focusedTile.nodeId
                        if (!_bookmarked.add(id)) _bookmarked.remove(id)
                        "Watchlist ${if (id in _bookmarked) "added" else "removed"}: ${focusedTile.title}"
                    }
                    ModalButton.CLOSE -> {
                        modalOpen = false
                        "Closed modal; restored focus to ${focusedTile.title}"
                    }
                }
            }
            NvTvAction.BACK -> {
                modalOpen = false
                "Dismissed modal via BACK; restored focus to ${focusedTile.title}"
            }
            NvTvAction.PLAY_PAUSE -> {
                isPlaying = !isPlaying
                "${if (isPlaying) "Playing" else "Paused"} ${focusedTile.title}"
            }
            NvTvAction.MENU -> {
                showOverscanGuides = !showOverscanGuides
                "Overscan guides: ${if (showOverscanGuides) "ON" else "OFF"}"
            }
            NvTvAction.CHANNEL_UP, NvTvAction.CHANNEL_DOWN -> "Ignored channel key while modal trap is active"
        }.also { lastSummary = it }
    }

    private fun recordLog(action: NvTvAction, keyCode: Int, wireBytes: Int, note: String) {
        if (_events.size >= MAX_LOG_ENTRIES) {
            _events.removeLast()
        }
        _events.addFirst(TvKeyLogEntry(nextSeq++, action, keyCode, wireBytes, note))
    }

    companion object {
        private const val SURFACE_ID = 1
        private const val MAX_LOG_ENTRIES = 32

        val DEFAULT_SHELVES: List<TvShelf> = listOf(
            TvShelf(
                "Featured Originals",
                listOf(
                    TvTile(101, "Alpine Horizon", "4K HDR10"),
                    TvTile(102, "Signal Drift", "Dolby Atmos"),
                    TvTile(103, "Orbital Relay", "60 fps"),
                    TvTile(104, "Night Foundry", "Director's Cut"),
                ),
            ),
            TvShelf(
                "Continue Watching",
                listOf(
                    TvTile(201, "Pacific Crossing", "42m left"),
                    TvTile(202, "Zero Latency", "18m left"),
                    TvTile(203, "Deep Current", "55m left"),
                    TvTile(204, "Solar Grid", "12m left"),
                ),
            ),
            TvShelf(
                "Live Channels",
                listOf(
                    TvTile(301, "CH 01 News", "Live"),
                    TvTile(302, "CH 02 Science", "Live"),
                    TvTile(303, "CH 03 Cinema", "Live"),
                    TvTile(304, "CH 04 Ambient", "Live"),
                ),
            ),
        )
    }
}
