package io.github.nativeview.compose

import androidx.compose.runtime.snapshots.Snapshot
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.BoxBorders
import io.github.nativeview.host.BoxShapeNative
import io.github.nativeview.host.FontSettings
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.SharedTransitions
import io.github.nativeview.host.TextRes
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvBoxShadowsView
import io.github.nativeview.host.generated.NvFilterListView
import io.github.nativeview.host.generated.NvMaskImageView
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables

private typealias Tables = SceneSemantics.Tables

/**
 * Applies runtime frames to a [NvSceneState] in O(changed): on the frame right after the last
 * applied one (same epoch) only removed, content-dirty (incl. inherited typography), moved, and
 * resource-dirty nodes (clean nodes bound to an id in `dirty_resources`) are rebuilt — every other
 * slot keeps its [NvNode] (and copied resource bytes) untouched. A redelivered frame is a no-op;
 * a gap rebuilds every node in place, a new epoch from fresh slots.
 */
object NvSceneCapture {
    /** Applies [s] to [into]; `false` when [s] was already applied. */
    fun capture(
        s: SceneReader,
        resources: NvResourceLookup,
        into: NvSceneState,
        components: NvComposeComponentRegistry = NvComposeComponentRegistry.EMPTY,
    ): Boolean {
        val relation = s.relationTo(into.frameId, into.sceneEpoch)
        if (relation == SceneReader.FRAME_SAME) return false
        // One atomic snapshot: composition never observes a half-applied frame.
        Snapshot.withMutableSnapshot { apply(s, resources, into, components, relation == SceneReader.FRAME_NEXT) }
        return true
    }

    private fun apply(
        s: SceneReader,
        resources: NvResourceLookup,
        into: NvSceneState,
        components: NvComposeComponentRegistry,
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
                NvOverlay(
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
                if (parentId != 0 && into[parentId]?.kind == NvNodeKind.SCROLL) scrollParents.add(parentId)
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
                if (hasTypoWatchers && !typoChanged && typoSlot >= 0 && s.hasTable(i, typoSlot)) {
                    typoChanged = true
                }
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
                for (ts in 0 until s.tableCount()) {
                    val watched = s.tableAtSlot(ts) ?: continue
                    if (watched.dirtyCount() == 0 && watched.detachedCount() == 0) continue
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
                if (comp?.watchesTypography == true) {
                    for (r in 0 until tr.rowCount()) {
                        val id = if (tr.isSparse()) tr.owner(r) else s.nodeId(r)
                        if (id == 0) continue
                        val i = if (tr.isSparse()) s.resolve(id) else r
                        if (i <= root || s.isInline(i) || components.resolveSlot(s, i) != slot) continue
                        if (!typoChanged && into[id]?.layoutDirection == s.facts().layoutDirectionAt(i)) continue
                        if (!rebuilt.add(id)) continue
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
            // If any dirty or moved 3D perspective stage / preserve-3d container changed, refresh its
            // direct children so inherited perspective and backface culling stay current.
            for (parentId in rebuilt.toList()) {
                val built = into[parentId] ?: continue
                val tf = built.transform
                if (tf != null && (tf.preserve3d || tf.perspective > 1e-6f)) {
                    for (cid in built.children) {
                        val ci = s.resolve(cid)
                        if (ci > root && !s.isInline(ci) && rebuilt.add(cid)) {
                            into.put(node(s, t, ci, resources, components, into[cid], reusable, style))
                        }
                    }
                }
            }
            // A resource rewritten in place leaves its users' rows clean: rebuild them from the index.
            for (k in 0 until s.dirtyResourceCount()) {
                val resId = s.dirtyResource(k)
                if (resId != 0 && (resId == into.rootBox.clipPathResId
                        || resId == into.rootBox.backgroundFillResId
                        || resId == into.rootBox.borderShapeResId
                        || resId == into.rootBox.boxShadowsResId
                        || resId == into.rootBox.boxBordersResId)) {
                    rootDirty = true
                }
                for (id in into.usersOf(resId).toList()) {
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
                if (parent.kind != NvNodeKind.SCROLL) continue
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
            into.setRoot(NvBox(), emptyList(), false)
        } else if (rootDirty) {
            into.setRoot(
                box(s, t, root, resources, into.rootBox, reusable),
                children(s, t, root),
                SceneSemantics.ownDisabled(s, t, root),
            )
        }
        into.setOverlays(
            nextOverlays,
            ov,
            s.facts().topmostModal(),
            s.facts().closeTarget(),
            s.facts().backHandler() != 0,
        )
        into.colorScheme = s.facts().colorScheme()
        into.sharedTransitions = SharedTransitions.extract(s, t.sharedTransition)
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
    private fun geometry(s: SceneReader, i: Int, prev: NvNode): NvNode {
        val g = parentRelative(s, i)
        if (prev.kind != NvNodeKind.SCROLL) {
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
        resources: NvResourceLookup,
        components: NvComposeComponentRegistry,
        prev: NvNode?,
        reusable: (Int) -> Boolean,
        style: SceneSemantics.TextStyle,
    ): NvNode {
        val compSlot = components.resolveSlot(s, i)
        val kind = if (compSlot >= 0) NvNodeKind.CONTAINER else SceneSemantics.kindOf(s, t, i)
        val g = parentRelative(s, i)
        var text = ""
        var accessibilityText: String? = null
        var textStyle = NvTextStyle()
        var runs: List<NvTextRun> = emptyList()
        var component: NvComponentSnapshot? = null
        var scrollAxes = NvTables.Values.ScrollAxes.NONE
        var overscrollBehaviorX = NvTables.Values.OverscrollBehavior.AUTO
        var overscrollBehaviorY = NvTables.Values.OverscrollBehavior.AUTO
        var requestedScrollSeq = 0
        var scrollOffset = NvScrollOffset.ZERO
        var scrollContentWidth = g[2]
        var scrollContentHeight = g[3]
        var fadingEdgeLength = 0f
        var scrollPaging = false
        var scrollSnap: io.github.nativeview.host.ScrollSnap.Config? = null
        var keyboardDismissMode = NvTables.Values.KeyboardDismissMode.NONE
        var wantsScrollSnap = false
        var wantsScrollPrepare = false
        if (compSlot >= 0) {
            val comp = components.componentAtSlot(compSlot)
            val tr = s.tableAtSlot(compSlot)
            if (comp != null && tr != null) {
                if (comp.watchesTypography) textStyle = textStyle(s, t, i, style, resources, prev?.textStyle, reusable)
                val prevSnap = if (prev != null && prev.componentSlot == compSlot) prev.component else null
                component = comp.capture(s, tr, i, resources, prevSnap, reusable)
            }
        } else when (kind) {
            NvNodeKind.TEXT -> {
                textStyle = textStyle(s, t, i, style, resources, prev?.textStyle, reusable)
                val pSlot = s.paragraphSlot(i)
                if (pSlot >= 0) {
                    val ps = s.paragraphs()
                    text = ps.text(pSlot)
                    if (ps.isTruncated(pSlot)) accessibilityText = ps.fullText(pSlot)
                    val rOff = ps.runOffset(pSlot)
                    val rLen = ps.runCount(pSlot)
                    val firstFamilyResId = if (rLen > 0) ps.runFontFamily(rOff) else 0
                    val firstFamily = decodeTextRes(firstFamilyResId, resources)
                    textStyle = textStyle.copy(
                        align = ps.textAlign(pSlot),
                        baseDirection = ps.baseDirection(pSlot),
                        fontFamily = firstFamily,
                        fontFamilyResId = firstFamilyResId,
                    )
                    if (rLen > 0) {
                        runs = List(rLen) { k ->
                            val idx = rOff + k
                            val fs = ps.runFontSize(idx)
                            val runFamilyResId = ps.runFontFamily(idx)
                            val runFvResId = ps.runFontVariations(idx)
                            val runFfResId = ps.runFontFeatures(idx)
                            NvTextRun(
                                text = ps.runText(pSlot, idx),
                                color = ps.runColor(idx),
                                background = ps.runBackground(idx),
                                fontSize = if (fs.isFinite() && fs > 0f) fs else SceneSemantics.DEFAULT_FONT_SIZE,
                                fontWeight = ps.runFontWeight(idx),
                                italic = ps.runFontStyle(idx) != NvTables.Values.FontStyle.NORMAL,
                                letterSpacing = SceneSemantics.finite(ps.runLetterSpacing(idx), 0f),
                                decoration = ps.runTextDecoration(idx),
                                hidden = (ps.runFlags(idx) and NvRuntimeAbi.TEXT_RUN_FLAG_HIDDEN) != 0,
                                fontFamily = decodeTextRes(runFamilyResId, resources),
                                fontFamilyResId = runFamilyResId,
                                fontVariations = decodeFontSettings(runFvResId, false, resources),
                                fontVariationsResId = runFvResId,
                                fontFeatures = decodeFontSettings(runFfResId, true, resources),
                                fontFeaturesResId = runFfResId,
                                baselineShift = SceneSemantics.finite(ps.runBaselineShift(idx), 0f),
                                decorationStyle = ps.runTextDecorationStyle(idx),
                            )
                        }
                    }
                } else {
                    val raw = s.text(t.text, s.rowOf(t.text, i), NvTables.Text.TEXT)
                    text = SceneSemantics.applyInheritedTextTransform(s, t, i, raw)
                }
            }
            NvNodeKind.SCROLL -> {
                val r = s.rowOf(t.scroll, i)
                scrollAxes = t.scroll!!.u32(r, NvTables.Scroll.AXES)
                overscrollBehaviorX = t.scroll.u32(r, NvTables.Scroll.OVERSCROLL_BEHAVIOR_X)
                overscrollBehaviorY = t.scroll.u32(r, NvTables.Scroll.OVERSCROLL_BEHAVIOR_Y)
                requestedScrollSeq = t.scroll.u32(r, NvTables.Scroll.REQUESTED_SCROLL_SEQ)
                val id = s.nodeId(i)
                scrollOffset = NvScrollOffset(s.scrollX(id), s.scrollY(id))
                val extent = scrollContent(s, i, g[2], g[3])
                scrollContentWidth = extent[0]
                scrollContentHeight = extent[1]
                fadingEdgeLength = maxOf(0f, SceneSemantics.finite(t.scroll.f32(r, NvTables.Scroll.FADING_EDGE_LENGTH), 0f))
                scrollPaging = t.scroll.bool(r, NvTables.Scroll.PAGING)
                scrollSnap = io.github.nativeview.host.ScrollSnap.capture(s, t, i)
                keyboardDismissMode = t.scroll.u32(r, NvTables.Scroll.KEYBOARD_DISMISS_MODE)
                val scrollEvents = t.scroll.events(r, NvTables.Scroll.EVENTS_WORD)
                wantsScrollSnap = (scrollEvents and NvTables.Values.ScrollEventSet.SNAP) != 0
                wantsScrollPrepare = (scrollEvents and NvTables.Values.ScrollEventSet.PREPARE) != 0
            }
            else -> Unit
        }
        if (compSlot < 0 && kind != NvNodeKind.TEXT) {
            val own = SceneSemantics.ownTextOf(s, t, i)
            if (own.isNotEmpty()) {
                text = own
                textStyle = textStyle(s, t, i, style, resources, prev?.textStyle, reusable)
            }
        }
        var sharedTransitionTag: String? = null
        var sharedTransitionRole = NvTables.Values.SharedTransitionRole.ELEMENT
        val stRow = s.rowOf(t.sharedTransition, i)
        if (stRow >= 0 && t.sharedTransition != null) {
            if (t.sharedTransition.u32(stRow, NvTables.SharedTransition.MODE) == NvTables.Values.HeroTransitionMode.NATIVE) {
                val rawTag = s.text(t.sharedTransition, stRow, NvTables.SharedTransition.TAG)
                if (!rawTag.isNullOrEmpty()) {
                    sharedTransitionTag = rawTag
                    sharedTransitionRole = t.sharedTransition.u32(stRow, NvTables.SharedTransition.ROLE)
                }
            }
        }
        val tf = NvTransform.of(s, t, i)
        val nodeBox = box(s, t, i, resources, prev?.box, reusable)
        val effectiveBox = if (tf != null && tf.backfaceCulled && !tf.preserve3d && nodeBox.visible) {
            nodeBox.copy(visible = false)
        } else {
            nodeBox
        }
        return NvNode(
            id = s.nodeId(i), kind = kind, x = g[0], y = g[1], width = g[2], height = g[3],
            box = effectiveBox, semantics = semantics(s, t, i, SceneSemantics.disabled(s, t, i)),
            pressable = SceneSemantics.pressable(s, t, i), ownDisabled = SceneSemantics.ownDisabled(s, t, i),
            pointerEventsNone = SceneSemantics.pointerEventsNone(s, t, i),
            children = children(s, t, i),
            text = text, accessibilityText = accessibilityText, textStyle = textStyle, runs = runs,
            componentSlot = compSlot, component = component, scrollAxes = scrollAxes,
            overscrollBehaviorX = overscrollBehaviorX, overscrollBehaviorY = overscrollBehaviorY,
            requestedScrollSeq = requestedScrollSeq, scrollOffset = scrollOffset,
            scrollContentWidth = scrollContentWidth, scrollContentHeight = scrollContentHeight,
            fadingEdgeLength = fadingEdgeLength,
            scrollPaging = scrollPaging,
            scrollSnap = scrollSnap,
            keyboardDismissMode = keyboardDismissMode,
            wantsScrollSnap = wantsScrollSnap,
            wantsScrollPrepare = wantsScrollPrepare,
            layoutDirection = s.facts().layoutDirectionAt(i),
            transform = tf,
            sharedTransitionTag = sharedTransitionTag,
            sharedTransitionRole = sharedTransitionRole,
        )
    }

    private fun box(
        s: SceneReader,
        t: Tables,
        i: Int,
        resources: NvResourceLookup,
        prevBox: NvBox?,
        reusable: (Int) -> Boolean,
    ): NvBox {
        val hidden = SceneSemantics.displayNone(s, i) || SceneSemantics.effectiveVisibilityHidden(s, t, i)
        val r = s.rowOf(t.visual, i)
        if (r < 0) return if (hidden) NvBox(visible = false) else NvBox()
        val v = t.visual!!
        val clipResId = v.u32(r, NvTables.Visual.CLIP_PATH)
        val clipPath = when {
            clipResId == 0 -> null
            prevBox != null && prevBox.clipPathResId == clipResId && reusable(clipResId) -> prevBox.clipPath
            else -> boxShape(resources, clipResId)
        }
        val bgFillResId = v.u32(r, NvTables.Visual.BACKGROUND_FILL)
        val bgFill = when {
            bgFillResId == 0 -> null
            prevBox != null && prevBox.backgroundFillResId == bgFillResId && reusable(bgFillResId) -> prevBox.backgroundFill
            else -> resources.resource(bgFillResId)
                ?.takeIf { it.kind == BackgroundFill.KIND }
                ?.let { BackgroundFill.decode(it.bytes) }
        }
        val borderShapeResId = v.u32(r, NvTables.Visual.BORDER_SHAPE)
        val borderShape = when {
            borderShapeResId == 0 -> null
            prevBox != null && prevBox.borderShapeResId == borderShapeResId && reusable(borderShapeResId) -> prevBox.borderShape
            else -> boxShape(resources, borderShapeResId)
        }
        val boxShadowsResId = v.u32(r, NvTables.Visual.BOX_SHADOWS)
        val boxShadows = if (boxShadowsResId == 0) null
            else if (prevBox != null && prevBox.boxShadowsResId == boxShadowsResId && reusable(boxShadowsResId)) prevBox.boxShadows
            else resources.resource(boxShadowsResId)?.takeIf { it.kind == NvBoxShadowsView.KIND }?.let { NvBoxShadowsView.decode(it.bytes) }
        val filterResId = v.u32(r, NvTables.Visual.FILTER)
        val filter = if (filterResId == 0) null
            else if (prevBox != null && prevBox.filterResId == filterResId && reusable(filterResId)) prevBox.filter
            else resources.resource(filterResId)?.takeIf { it.kind == NvFilterListView.KIND }?.let { NvFilterListView.decode(it.bytes) }
        val boxBordersResId = v.u32(r, NvTables.Visual.BOX_BORDERS)
        val boxBorders = if (boxBordersResId == 0) null
            else if (prevBox != null && prevBox.boxBordersResId == boxBordersResId && reusable(boxBordersResId)) prevBox.boxBorders
            else resources.resource(boxBordersResId)?.takeIf { it.kind == BoxBorders.KIND }?.let { BoxBorders.decode(it.bytes) }
        val maskImageResId = v.u32(r, NvTables.Visual.MASK_IMAGE)
        val maskImage = if (maskImageResId == 0) null else if (prevBox != null && prevBox.maskImageResId == maskImageResId && reusable(maskImageResId)) prevBox.maskImage else resources.resource(maskImageResId)?.takeIf { it.kind == NvMaskImageView.KIND }?.let { NvMaskImageView.decode(it.bytes) }
        val mixBlendMode = v.u32(r, NvTables.Visual.MIX_BLEND_MODE).let { if (SceneSemantics.isValidBlendMode(it)) it else NvTables.Values.BlendMode.NORMAL }
        val clipsOverflow = v.u32(r, NvTables.Visual.OVERFLOW_X) != NvTables.Values.Overflow.VISIBLE
            || v.u32(r, NvTables.Visual.OVERFLOW_Y) != NvTables.Values.Overflow.VISIBLE
        return NvBox(
            background = v.color(r, NvTables.Visual.BACKGROUND), backgroundFill = bgFill, backgroundFillResId = bgFillResId,
            borderColor = v.color(r, NvTables.Visual.BORDER_COLOR),
            borderWidth = maxOf(0f, SceneSemantics.finite(v.f32(r, NvTables.Visual.BORDER_WIDTH), 0f)),
            borderStyle = v.u32(r, NvTables.Visual.BORDER_STYLE),
            boxBorders = boxBorders, boxBordersResId = boxBordersResId,
            isRtl = s.facts().layoutDirectionAt(i) == NvRuntimeAbi.LAYOUT_DIR_RTL,
            radius = maxOf(0f, SceneSemantics.finite(v.f32(r, NvTables.Visual.BORDER_RADIUS), 0f)),
            continuousCorners = v.u32(r, NvTables.Visual.CORNER_CURVE) == NvTables.Values.CornerCurve.CONTINUOUS,
            clipsOverflow = clipsOverflow, clipPath = clipPath, clipPathResId = clipResId,
            borderShape = borderShape, borderShapeResId = borderShapeResId,
            boxShadows = boxShadows, boxShadowsResId = boxShadowsResId, filter = filter, filterResId = filterResId,
            mixBlendMode = mixBlendMode, maskImage = maskImage, maskImageResId = maskImageResId,
            outlineColor = v.color(r, NvTables.Visual.OUTLINE_COLOR),
            outlineWidth = maxOf(0f, SceneSemantics.finite(v.f32(r, NvTables.Visual.OUTLINE_WIDTH), 0f)),
            outlineOffset = SceneSemantics.finite(v.f32(r, NvTables.Visual.OUTLINE_OFFSET), 0f),
            outlineStyle = v.u32(r, NvTables.Visual.OUTLINE_STYLE),
            opacity = SceneSemantics.finite(v.f32(r, NvTables.Visual.OPACITY), 1f).coerceIn(0f, 1f),
            zIndex = v.i32(r, NvTables.Visual.Z_INDEX), visible = !hidden,
        )
    }

    private fun textStyle(
        s: SceneReader,
        t: Tables,
        i: Int,
        st: SceneSemantics.TextStyle,
        resources: NvResourceLookup,
        prev: NvTextStyle?,
        reusable: (Int) -> Boolean,
    ): NvTextStyle {
        st.resolve(s, t, i)
        val baseDir = if (s.facts().layoutDirectionAt(i) == NvRuntimeAbi.LAYOUT_DIR_RTL) {
            NvRuntimeAbi.BASE_DIR_RTL
        } else {
            NvRuntimeAbi.BASE_DIR_LTR
        }
        fun settings(resId: Int, features: Boolean, prevId: Int?, prevValue: FontSettings?): FontSettings? = when {
            resId == 0 -> null
            prevId == resId && reusable(resId) -> prevValue
            else -> decodeFontSettings(resId, features, resources)
        }
        val fontFamily = when {
            st.fontFamily == 0 -> ""
            prev?.fontFamilyResId == st.fontFamily && reusable(st.fontFamily) -> prev.fontFamily
            else -> decodeTextRes(st.fontFamily, resources)
        }
        return NvTextStyle(
            color = st.color, fontSize = st.fontSize, fontWeight = st.fontWeight, italic = st.italic,
            align = st.align, baseDirection = baseDir, fontFamily = fontFamily, fontFamilyResId = st.fontFamily,
            userSelect = st.userSelect, letterSpacing = st.letterSpacing,
            fontVariations = settings(st.fontVariations, false, prev?.fontVariationsResId, prev?.fontVariations),
            fontVariationsResId = st.fontVariations,
            fontFeatures = settings(st.fontFeatures, true, prev?.fontFeaturesResId, prev?.fontFeatures),
            fontFeaturesResId = st.fontFeatures,
            decoration = st.textDecoration,
            decorationStyle = st.textDecorationStyle,
        )
    }

    /** Resource [resId] of `nv.res.text`, `""` when none or malformed. */
    private fun decodeTextRes(resId: Int, resources: NvResourceLookup): String =
        if (resId == 0) {
            ""
        } else {
            resources.resource(resId)
                ?.takeIf { it.kind == TextRes.KIND }
                ?.let { TextRes.decode(it.bytes) }
                ?: ""
        }

    /** Resource [resId] of `nv.res.font_variations` / (`features`) `nv.res.font_features`, `null` when none. */
    private fun decodeFontSettings(resId: Int, features: Boolean, resources: NvResourceLookup): FontSettings? =
        if (resId == 0) {
            null
        } else {
            resources.resource(resId)
                ?.takeIf { it.kind == (if (features) FontSettings.FEATURES_KIND else FontSettings.VARIATIONS_KIND) }
                ?.let { FontSettings.decode(it.bytes, features) }
                ?.takeIf { !it.isEmpty() }
        }

    private fun semantics(s: SceneReader, t: Tables, i: Int, disabled: Boolean): NvSemantics {
        val testRow = s.rowOf(t.debugId, i)
        val testId = if (testRow >= 0) s.text(t.debugId, testRow, NvTables.DebugId.TEST_ID) else ""
        val hiddenStyle = SceneSemantics.displayNone(s, i) ||
            SceneSemantics.effectiveVisibilityHidden(s, t, i) ||
            SceneSemantics.hasHiddenA11yAncestor(s, t, i)
        val r = s.rowOf(t.accessibility, i)
        if (r < 0) return NvSemantics(testId = testId, hidden = hiddenStyle, disabled = disabled)
        val a = t.accessibility!!
        val hidden = a.bool(r, NvTables.Accessibility.HIDDEN) || hiddenStyle
        val presentation = SceneSemantics.isEffectivePresentation(s, t, i, r)
        val rawRole = if (a.isPresent(r, NvTables.Accessibility.ROLE)) a.u32(r, NvTables.Accessibility.ROLE) else null
        val role = if (rawRole == NvTables.Values.AriaRole.PRESENTATION && !presentation) null else rawRole
        if (hidden || presentation) return NvSemantics(role = role, testId = testId, hidden = hidden, disabled = disabled)
        fun optFinite(field: io.github.nativeview.host.FieldSpec): Float? =
            if (a.isPresent(r, field)) a.f32(r, field).takeIf { it.isFinite() } else null
        return NvSemantics(
            role = role, label = s.text(a, r, NvTables.Accessibility.LABEL), hint = s.text(a, r, NvTables.Accessibility.HINT),
            testId = testId, hidden = false, disabled = disabled,
            current = if (a.isPresent(r, NvTables.Accessibility.CURRENT)) a.u32(r, NvTables.Accessibility.CURRENT) else null,
            valueText = s.text(a, r, NvTables.Accessibility.VALUE_TEXT),
            selected = if (a.isPresent(r, NvTables.Accessibility.SELECTED)) a.u32(r, NvTables.Accessibility.SELECTED) else null,
            live = if (a.isPresent(r, NvTables.Accessibility.LIVE)) a.u32(r, NvTables.Accessibility.LIVE) else null,
            expanded = if (a.isPresent(r, NvTables.Accessibility.EXPANDED)) a.u32(r, NvTables.Accessibility.EXPANDED) else null,
            checked = if (a.isPresent(r, NvTables.Accessibility.CHECKED)) a.u32(r, NvTables.Accessibility.CHECKED) else null,
            valueMin = optFinite(NvTables.Accessibility.VALUE_MIN),
            valueMax = optFinite(NvTables.Accessibility.VALUE_MAX),
            valueNow = optFinite(NvTables.Accessibility.VALUE_NOW),
            required = a.bool(r, NvTables.Accessibility.REQUIRED),
        )
    }
}

/** Active `nv.res.box_shape` resource [resId] (`Visual::clip_path` or `border_shape`), or `null`. */
private fun boxShape(resources: NvResourceLookup, resId: Int): NvBoxShape? =
    resources.resource(resId)
        ?.takeIf { it.kind == BoxShapeNative.RESOURCE_KIND }
        ?.let { BoxShapeNative.copyActiveBytes(it.bytes) }
        ?.let(::NvBoxShape)
