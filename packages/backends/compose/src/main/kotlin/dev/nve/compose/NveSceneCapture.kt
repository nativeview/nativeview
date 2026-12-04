package dev.nve.compose

import androidx.compose.runtime.snapshots.Snapshot
import dev.nve.host.SceneReader
import dev.nve.host.SceneSemantics
import dev.nve.host.generated.NveRuntimeAbi
import dev.nve.host.generated.NveTables

private typealias Tables = SceneSemantics.Tables

/**
 * Applies runtime frames to a [NveSceneState] in O(changed): on the frame right after the last
 * applied one (same epoch) only removed, content-dirty (incl. inherited typography), moved, and
 * resource-dirty nodes (clean nodes bound to an id in `dirty_resources`) are rebuilt — every other
 * slot keeps its [NveNode] (and copied resource bytes) untouched. A redelivered frame is a no-op;
 * a gap rebuilds every node in place, a new epoch from fresh slots.
 */
object NveSceneCapture {
    /** Applies [s] to [into]; `false` when [s] was already applied. */
    fun capture(
        s: SceneReader,
        resources: NveResourceLookup,
        into: NveSceneState,
        components: NveComposeComponentRegistry = NveComposeComponentRegistry.EMPTY,
    ): Boolean {
        val relation = s.relationTo(into.frameId, into.sceneEpoch)
        if (relation == SceneReader.FRAME_SAME) return false
        // One atomic snapshot: composition never observes a half-applied frame.
        Snapshot.withMutableSnapshot { apply(s, resources, into, components, relation == SceneReader.FRAME_NEXT) }
        return true
    }

    private fun apply(
        s: SceneReader,
        resources: NveResourceLookup,
        into: NveSceneState,
        components: NveComposeComponentRegistry,
        chained: Boolean,
    ) {
        val t = SceneSemantics.Tables().bind(s)
        val componentsRebound = components.bind(s)
        val incremental = chained && !componentsRebound
        val style = SceneSemantics.TextStyle()
        val root = SceneSemantics.ROOT_INDEX
        // Copied resources stay valid along an unbroken chain of one epoch, minus the ids this
        // frame (re)defined: a skipped frame's dirty list is lost, a new epoch reuses ids.
        val reusable = { id: Int -> chained && id != 0 && !s.isResourceDirty(id) }
        var rootDirty = !incremental
        val ov = s.overlays()
        val nextOverlays = if (ov.count() == 0) {
            emptyList()
        } else {
            List(ov.count()) { k ->
                NveOverlay(
                    id = ov.nodeId(k),
                    x = ov.x(k),
                    y = ov.y(k),
                    width = ov.width(k),
                    height = ov.height(k),
                    flags = ov.flags(k),
                    layer = ov.layer(k),
                    backdropColor = ov.backdropColor(k),
                )
            }
        }
        // Closed (HIDDEN) overlay subtrees stay captured (keep-alive): only hoisted roots leave
        // their parent's `children` (rendered from `overlays`); a closed or un-hoisted one stays
        // nested and invisible, so reopening shows the same nodes without a rebuild.
        if (incremental) {
            for (k in 0 until s.removedCount()) into.remove(s.removedId(k))
            val rebuilt = HashSet<Int>(s.dirtyCount() + s.movedCount())
            val scrollParents = HashSet<Int>()
            fun markScrollParent(i: Int) {
                val parentId = s.parent(i)
                if (parentId != 0 && into[parentId]?.kind == NveNodeKind.SCROLL) scrollParents.add(parentId)
            }
            var hasTypoWatchers = false
            var hasChildWatchers = false
            for (k in 0 until components.activeCount()) {
                val comp = components.componentAtSlot(components.activeSlot(k)) ?: continue
                if (comp.watchesTypography) hasTypoWatchers = true
                if (comp.watchesChildren) hasChildWatchers = true
            }
            fun rebuildIfChildWatcherParent(childIdx: Int) {
                if (!hasChildWatchers || childIdx <= root) return
                val parentId = s.parent(childIdx)
                if (parentId == 0) return
                val pIdx = s.resolve(parentId)
                if (pIdx <= root || s.isInline(pIdx)) return
                val pSlot = components.resolveSlot(s, pIdx)
                if (pSlot < 0 || components.componentAtSlot(pSlot)?.watchesChildren != true) return
                if (!rebuilt.add(parentId)) return
                into.put(node(s, t, pIdx, resources, components, into[parentId], reusable, style))
                markScrollParent(pIdx)
            }
            val typo = if (hasTypoWatchers) t.typography else null
            var typoChanged = typo != null && (typo.dirtyCount() > 0 || typo.detachedCount() > 0)
            val typoSlot = typo?.slot() ?: -1
            for (d in 0 until s.dirtyCount()) {
                val i = s.dirtyIndex(d)
                if (hasTypoWatchers && !typoChanged && typoSlot >= 0 && s.hasTable(i, typoSlot)) typoChanged = true
                if (i == root) {
                    rootDirty = true
                    continue
                }
                val id = s.nodeId(i)
                if (s.isInline(i)) {
                    into.remove(id)
                    markScrollParent(i)
                    rebuildIfChildWatcherParent(i)
                    continue
                }
                into.put(node(s, t, i, resources, components, into[id], reusable, style))
                rebuilt.add(id)
                markScrollParent(i)
                rebuildIfChildWatcherParent(i)
            }
            if (hasChildWatchers) {
                for (watched in arrayOf(t.layout, t.input)) {
                    if (watched == null) continue
                    for (d in 0 until watched.dirtyCount()) rebuildIfChildWatcherParent(s.resolve(watched.dirtyOwner(d)))
                    for (d in 0 until watched.detachedCount()) rebuildIfChildWatcherParent(s.resolve(watched.detachedOwner(d)))
                }
            }
            // Table-major dirty/detached owners for active component tables not already rebuilt above.
            for (k in 0 until components.activeCount()) {
                val slot = components.activeSlot(k)
                val comp = components.componentAtSlot(slot)
                val tr = s.tableAtSlot(slot) ?: continue
                for (d in 0 until tr.dirtyCount()) {
                    val id = tr.dirtyOwner(d)
                    val i = s.resolve(id)
                    if (i <= root || s.isInline(i) || !rebuilt.add(id)) continue
                    into.put(node(s, t, i, resources, components, into[id], reusable, style))
                    markScrollParent(i)
                }
                for (d in 0 until tr.detachedCount()) {
                    val id = tr.detachedOwner(d)
                    val i = s.resolve(id)
                    if (i <= root || s.isInline(i) || !rebuilt.add(id)) continue
                    into.put(node(s, t, i, resources, components, into[id], reusable, style))
                    markScrollParent(i)
                }
                if (typoChanged && comp?.watchesTypography == true) {
                    for (r in 0 until tr.rowCount()) {
                        val id = if (tr.isSparse()) tr.owner(r) else s.nodeId(r)
                        if (id == 0) continue
                        val i = if (tr.isSparse()) s.resolve(id) else r
                        if (i <= root || s.isInline(i) || components.resolveSlot(s, i) != slot || !rebuilt.add(id)) continue
                        into.put(node(s, t, i, resources, components, into[id], reusable, style))
                        markScrollParent(i)
                    }
                }
            }
            for (m in 0 until s.movedCount()) {
                val i = s.movedIndex(m)
                if (i == root || s.isInline(i)) continue
                val id = s.nodeId(i)
                val prev = into[id]
                into.put(prev?.let { geometry(s, i, it) } ?: node(s, t, i, resources, components, null, reusable, style))
                rebuilt.add(id)
                markScrollParent(i)
            }
            // A resource rewritten in place leaves its users' rows clean: rebuild them from the index.
            for (k in 0 until s.dirtyResourceCount()) {
                for (id in into.usersOf(s.dirtyResource(k)).toList()) {
                    val i = s.resolve(id)
                    if (i <= root || s.isInline(i) || !rebuilt.add(id)) continue
                    into.put(node(s, t, i, resources, components, into[id], reusable, style))
                }
            }
            // Recompute precomputed scroll extent only for clean scroll parents whose children changed,
            // writing the slot only when `(scrollContentWidth, scrollContentHeight)` actually changed.
            for (parentId in scrollParents) {
                if (parentId in rebuilt) continue
                val parent = into[parentId] ?: continue
                if (parent.kind != NveNodeKind.SCROLL) continue
                val p = s.resolve(parentId)
                if (p <= root) continue
                val extent = scrollContent(s, p, parent.width, parent.height)
                if (extent[0] != parent.scrollContentWidth || extent[1] != parent.scrollContentHeight) {
                    into.put(parent.copy(scrollContentWidth = extent[0], scrollContentHeight = extent[1]))
                }
            }
        } else {
            if (s.sceneEpoch() != into.sceneEpoch) into.clear()
            val live = HashSet<Int>(s.nodeCapacity())
            for (i in root + 1 until s.nodeCapacity()) {
                if (!s.isLive(i) || s.isInline(i)) continue
                val id = s.nodeId(i)
                into.put(node(s, t, i, resources, components, if (componentsRebound) null else into[id], reusable, style))
                live.add(id)
            }
            into.retainOnly(live)
        }
        if (!s.isLive(root)) {
            into.setRoot(NveBox(), emptyList())
        } else if (rootDirty) {
            into.setRoot(box(s, t, root), children(s, t, root))
        }
        into.setOverlays(nextOverlays, ov, s.facts().topmostModal(), s.facts().closeTarget())
        into.applyScrollOffsets(s)
        into.setFrame(s.frameId(), s.sceneEpoch())
    }

    private fun children(s: SceneReader, t: Tables, i: Int): List<Int> {
        if (s.paragraphSlot(i) >= 0) return emptyList()
        val count = s.childCount(i)
        if (count == 0) return emptyList()
        val out = ArrayList<Int>(count)
        for (k in 0 until count) {
            val id = s.childId(i, k)
            val c = s.resolve(id)
            if (c > 0 && !s.isInline(c) && !SceneSemantics.isHoisted(s, c)) out.add(id)
        }
        return out
    }

    private fun parentRelative(s: SceneReader, i: Int): FloatArray {
        val parentId = s.parent(i)
        val p = if (parentId == 0) -1 else s.resolve(parentId)
        val nested = p > SceneSemantics.ROOT_INDEX
        return floatArrayOf(
            SceneSemantics.finite(s.x(i) - (if (nested) s.x(p) else 0f), 0f),
            SceneSemantics.finite(s.y(i) - (if (nested) s.y(p) else 0f), 0f),
            maxOf(0f, SceneSemantics.finite(s.width(i), 0f)),
            maxOf(0f, SceneSemantics.finite(s.height(i), 0f)),
        )
    }

    /** Precomputed `(contentW, contentH)` of scroll container [i] from its live children's rects. */
    private fun scrollContent(s: SceneReader, i: Int, width: Float, height: Float): FloatArray {
        var contentW = width
        var contentH = height
        val sx = s.x(i)
        val sy = s.y(i)
        val count = s.childCount(i)
        for (k in 0 until count) {
            val c = s.resolve(s.childId(i, k))
            if (c <= SceneSemantics.ROOT_INDEX || s.isInline(c)) continue
            val cx = SceneSemantics.finite(s.x(c) - sx, 0f)
            val cy = SceneSemantics.finite(s.y(c) - sy, 0f)
            val cw = maxOf(0f, SceneSemantics.finite(s.width(c), 0f))
            val ch = maxOf(0f, SceneSemantics.finite(s.height(c), 0f))
            contentW = maxOf(contentW, cx + cw)
            contentH = maxOf(contentH, cy + ch)
        }
        return floatArrayOf(contentW, contentH)
    }

    /** [prev] with node [i]'s new geometry (a moved node's content is unchanged). */
    private fun geometry(s: SceneReader, i: Int, prev: NveNode): NveNode {
        val g = parentRelative(s, i)
        if (prev.kind != NveNodeKind.SCROLL) {
            return prev.copy(x = g[0], y = g[1], width = g[2], height = g[3])
        }
        val extent = scrollContent(s, i, g[2], g[3])
        return prev.copy(
            x = g[0], y = g[1], width = g[2], height = g[3],
            scrollContentWidth = extent[0], scrollContentHeight = extent[1],
        )
    }

    private fun node(
        s: SceneReader,
        t: Tables,
        i: Int,
        resources: NveResourceLookup,
        components: NveComposeComponentRegistry,
        prev: NveNode?,
        reusable: (Int) -> Boolean,
        style: SceneSemantics.TextStyle,
    ): NveNode {
        val compSlot = components.resolveSlot(s, i)
        val kind = if (compSlot >= 0) NveNodeKind.CONTAINER else SceneSemantics.kindOf(s, t, i)
        val g = parentRelative(s, i)
        var text = ""
        var textStyle = NveTextStyle()
        var runs: List<NveTextRun> = emptyList()
        var input: NveInput? = null
        var component: NveComponentSnapshot? = null
        var scrollAxes = NveTables.Values.ScrollAxes.NONE
        var overscrollBehaviorX = NveTables.Values.OverscrollBehavior.AUTO
        var overscrollBehaviorY = NveTables.Values.OverscrollBehavior.AUTO
        var requestedScrollSeq = 0
        var scrollOffset = NveScrollOffset.ZERO
        var scrollContentWidth = g[2]
        var scrollContentHeight = g[3]
        if (compSlot >= 0) {
            val comp = components.componentAtSlot(compSlot)
            val tr = s.tableAtSlot(compSlot)
            if (comp != null && tr != null) {
                val prevSnap = if (prev != null && prev.componentSlot == compSlot) prev.component else null
                component = comp.capture(s, tr, i, resources, prevSnap, reusable)
            }
        } else when (kind) {
            NveNodeKind.TEXT -> {
                textStyle = textStyle(s, t, i, style)
                val pSlot = s.paragraphSlot(i)
                if (pSlot >= 0) {
                    val ps = s.paragraphs()
                    text = ps.text(pSlot)
                    val rOff = ps.runOffset(pSlot)
                    val rLen = ps.runCount(pSlot)
                    val firstFamily = if (rLen > 0) ps.runFontFamily(rOff) else ""
                    textStyle = textStyle.copy(
                        align = ps.textAlign(pSlot),
                        baseDirection = ps.baseDirection(pSlot),
                        fontFamily = firstFamily,
                    )
                    if (rLen > 0) {
                        runs = List(rLen) { k ->
                            val idx = rOff + k
                            val fs = ps.runFontSize(idx)
                            NveTextRun(
                                text = ps.runText(pSlot, idx),
                                color = ps.runColor(idx),
                                background = ps.runBackground(idx),
                                fontSize = if (fs.isFinite() && fs > 0f) fs else SceneSemantics.DEFAULT_FONT_SIZE,
                                fontWeight = ps.runFontWeight(idx),
                                italic = ps.runFontStyle(idx) != NveTables.Values.FontStyle.NORMAL,
                                letterSpacing = SceneSemantics.finite(ps.runLetterSpacing(idx), 0f),
                                decoration = ps.runTextDecoration(idx),
                                hidden = (ps.runFlags(idx) and NveRuntimeAbi.TEXT_RUN_FLAG_HIDDEN) != 0,
                                fontFamily = ps.runFontFamily(idx),
                            )
                        }
                    }
                } else {
                    text = s.text(t.text, s.rowOf(t.text, i), NveTables.Text.TEXT)
                }
            }
            NveNodeKind.INPUT -> {
                val r = s.rowOf(t.input, i)
                val table = t.input!!
                textStyle = textStyle(s, t, i, style)
                input = NveInput(
                    value = s.text(table, r, NveTables.TextInput.VALUE),
                    placeholder = s.text(table, r, NveTables.TextInput.PLACEHOLDER),
                    secure = table.bool(r, NveTables.TextInput.SECURE),
                    multiline = table.bool(r, NveTables.TextInput.MULTILINE),
                    readOnly = table.bool(r, NveTables.TextInput.READ_ONLY),
                    inputKind = table.u32(r, NveTables.TextInput.INPUT_KIND),
                    inputMode = table.u32(r, NveTables.TextInput.INPUT_MODE),
                    autofill = if (table.isPresent(r, NveTables.TextInput.AUTOFILL)) table.u32(r, NveTables.TextInput.AUTOFILL) else null,
                    maxLength = table.u32(r, NveTables.TextInput.MAX_LENGTH),
                )
            }
            NveNodeKind.SCROLL -> {
                val r = s.rowOf(t.scroll, i)
                scrollAxes = t.scroll!!.u32(r, NveTables.Scroll.AXES)
                overscrollBehaviorX = t.scroll.u32(r, NveTables.Scroll.OVERSCROLL_BEHAVIOR_X)
                overscrollBehaviorY = t.scroll.u32(r, NveTables.Scroll.OVERSCROLL_BEHAVIOR_Y)
                requestedScrollSeq = t.scroll.u32(r, NveTables.Scroll.REQUESTED_SCROLL_SEQ)
                val id = s.nodeId(i)
                scrollOffset = NveScrollOffset(s.scrollX(id), s.scrollY(id))
                val extent = scrollContent(s, i, g[2], g[3])
                scrollContentWidth = extent[0]
                scrollContentHeight = extent[1]
            }
            NveNodeKind.CONTAINER -> Unit
        }
        return NveNode(
            id = s.nodeId(i), kind = kind, x = g[0], y = g[1], width = g[2], height = g[3],
            box = box(s, t, i), semantics = semantics(s, t, i, SceneSemantics.disabled(s, t, i)),
            pressable = SceneSemantics.pressable(s, t, i), children = children(s, t, i),
            text = text, textStyle = textStyle, runs = runs, input = input,
            componentSlot = compSlot, component = component, scrollAxes = scrollAxes,
            overscrollBehaviorX = overscrollBehaviorX, overscrollBehaviorY = overscrollBehaviorY,
            requestedScrollSeq = requestedScrollSeq, scrollOffset = scrollOffset,
            scrollContentWidth = scrollContentWidth, scrollContentHeight = scrollContentHeight,
        )
    }

    private fun box(s: SceneReader, t: Tables, i: Int): NveBox {
        val displayNone = SceneSemantics.displayNone(s, i)
        val r = s.rowOf(t.visual, i)
        if (r < 0) return if (displayNone) NveBox(visible = false) else NveBox()
        val v = t.visual!!
        return NveBox(
            background = v.color(r, NveTables.Visual.BACKGROUND),
            borderColor = v.color(r, NveTables.Visual.BORDER_COLOR),
            borderWidth = maxOf(0f, SceneSemantics.finite(v.f32(r, NveTables.Visual.BORDER_WIDTH), 0f)),
            radius = maxOf(0f, SceneSemantics.finite(v.f32(r, NveTables.Visual.BORDER_RADIUS), 0f)),
            opacity = SceneSemantics.finite(v.f32(r, NveTables.Visual.OPACITY), 1f).coerceIn(0f, 1f),
            zIndex = v.i32(r, NveTables.Visual.Z_INDEX),
            visible = !displayNone && v.u32(r, NveTables.Visual.VISIBILITY) != NveTables.Values.Visibility.HIDDEN,
        )
    }

    private fun textStyle(s: SceneReader, t: Tables, i: Int, st: SceneSemantics.TextStyle): NveTextStyle {
        st.resolve(s, t, i)
        return NveTextStyle(st.color, st.fontSize, st.fontWeight, st.italic, st.align, userSelect = st.userSelect)
    }

    private fun semantics(s: SceneReader, t: Tables, i: Int, disabled: Boolean): NveSemantics {
        val testRow = s.rowOf(t.debugId, i)
        val testId = if (testRow >= 0) s.text(t.debugId, testRow, NveTables.DebugId.TEST_ID) else ""
        val r = s.rowOf(t.accessibility, i)
        if (r < 0) return NveSemantics(testId = testId, disabled = disabled)
        val a = t.accessibility!!
        return NveSemantics(
            role = if (a.isPresent(r, NveTables.Accessibility.ROLE)) a.u32(r, NveTables.Accessibility.ROLE) else null,
            label = s.text(a, r, NveTables.Accessibility.LABEL),
            hint = s.text(a, r, NveTables.Accessibility.HINT),
            testId = testId,
            hidden = a.bool(r, NveTables.Accessibility.HIDDEN),
            disabled = disabled,
        )
    }
}
