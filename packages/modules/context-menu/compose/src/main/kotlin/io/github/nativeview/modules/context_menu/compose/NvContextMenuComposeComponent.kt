package io.github.nativeview.modules.context_menu.compose

import android.view.WindowManager
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupPositionProvider
import androidx.compose.ui.window.PopupProperties
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvNodeSubtree
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.Key64
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.modules.context_menu.AccessoryPlacement
import io.github.nativeview.modules.context_menu.ContextMenuModel
import io.github.nativeview.modules.context_menu.generated.NvContextMenuTables
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.math.roundToInt

/** Compose-immutable snapshot of an `nv.context_menu` node captured during `NvSceneCapture`. */
@Immutable
data class NvContextMenuSnapshot(
    val spec: ContextMenuModel.Spec,
    val deferred: ContextMenuModel.Deferred,
    override val resourceId: Int,
    val deferredResourceId: Int,
    val disabled: Boolean,
    val label: String,
    val dismissRevision: Int = 0,
) : NvComponentSnapshot

/**
 * Pluggable Jetpack Compose [NvComposeNativeViewComponent] for `nv.context_menu`: wraps
 * [children] with non-intrusive long-press detection (`pointerInput`) and mounts a Material 3
 * [DropdownMenu] supporting nested submenus, inline sections, tri-state check indicators,
 * destructive error tint, subtitles, and live deferred item updates.
 */
@Stable
class NvContextMenuComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 = NvContextMenuTables.ContextMenu.KEY

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NvResourceLookup,
        prev: NvComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NvComponentSnapshot? {
        val model = ContextMenuModel.decode(scene, table, nodeIndex) ?: return null
        val prevSnap = prev as? NvContextMenuSnapshot
        val specRes = model.specResourceId()
        val defRes = model.deferredResourceId()
        val spec = if (prevSnap != null && prevSnap.resourceId == specRes && reusable(specRes)) {
            prevSnap.spec
        } else {
            decodeSpec(resources, specRes)
        }
        val deferred = if (prevSnap != null && prevSnap.deferredResourceId == defRes && reusable(defRes)) {
            prevSnap.deferred
        } else {
            decodeDeferred(resources, defRes)
        }
        return NvContextMenuSnapshot(
            spec = spec,
            deferred = deferred,
            resourceId = specRes,
            deferredResourceId = defRes,
            disabled = model.disabled(),
            label = model.label(),
            dismissRevision = model.dismissRevision(),
        )
    }

    @Composable
    override fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        controller: NvSurfaceController,
        visible: Boolean,
        children: @Composable () -> Unit,
    ) {
        val snap = snapshot as? NvContextMenuSnapshot ?: return
        val enabled = visible && !snap.disabled && !node.semantics.disabled && !node.pointerEventsNone
        val canOpen = enabled && snap.spec.items.isNotEmpty()
        var expanded by remember(node.id) { mutableStateOf(false) }
        val submenuPath = remember(node.id) { mutableStateListOf<Int>() }
        var lastDismissRevision by remember(node.id) { mutableIntStateOf(snap.dismissRevision) }
        val latestSnap by rememberUpdatedState(snap)
        val latestController by rememberUpdatedState(controller)
        val densityPx = LocalDensity.current.density

        LaunchedEffect(canOpen) {
            if (!canOpen && expanded) {
                expanded = false
                submenuPath.clear()
                dispatchEvent(latestController, node.id, NvContextMenuTables.ContextMenu.Event.WILL_CLOSE)
                dispatchEvent(latestController, node.id, NvContextMenuTables.ContextMenu.Event.DID_CLOSE)
            }
        }

        LaunchedEffect(snap.dismissRevision) {
            if (snap.dismissRevision != lastDismissRevision) {
                lastDismissRevision = snap.dismissRevision
                if (expanded) {
                    expanded = false
                    submenuPath.clear()
                    dispatchEvent(latestController, node.id, NvContextMenuTables.ContextMenu.Event.WILL_CLOSE)
                    dispatchEvent(latestController, node.id, NvContextMenuTables.ContextMenu.Event.DID_CLOSE)
                }
            }
        }

        val isDark = isSystemInDarkTheme()
        val destructiveColor = Color(Rgba.toArgb(ContextMenuModel.destructiveRgba(isDark)))
        val subtitleColor = Color(Rgba.toArgb(ContextMenuModel.subtitleRgba(isDark)))
        val padX = ContextMenuModel.paddingXDp().dp
        val padY = ContextMenuModel.paddingYDp().dp

        val semanticsMod = if (snap.label.isNotEmpty()) {
            modifier.semantics { contentDescription = snap.label }
        } else {
            modifier
        }

        // Non-intrusive pointerInput long-press observer: does not consume taps or hijack child semantics.
        val triggerMod = if (canOpen) {
            semanticsMod.pointerInput(node.id) {
                val longPressTimeoutMs = viewConfiguration.longPressTimeoutMillis
                val touchSlopSq = viewConfiguration.touchSlop * viewConfiguration.touchSlop
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                    val downPos = down.position
                    val completedBeforeTimeout = withTimeoutOrNull(longPressTimeoutMs) {
                        while (true) {
                            val event = awaitPointerEvent(PointerEventPass.Initial)
                            val change = event.changes.firstOrNull { it.id == down.id } ?: return@withTimeoutOrNull true
                            if (!change.pressed) return@withTimeoutOrNull true
                            val delta = change.position - downPos
                            if ((delta.x * delta.x + delta.y * delta.y) > touchSlopSq) {
                                return@withTimeoutOrNull true
                            }
                        }
                    }
                    if (completedBeforeTimeout == null) {
                        val cur = latestSnap
                        submenuPath.clear()
                        dispatchEvent(latestController, node.id, NvContextMenuTables.ContextMenu.Event.WILL_OPEN)
                        expanded = true
                        emitPendingDeferred(latestController, node.id, cur.spec.items, cur.deferred, 0, mutableSetOf())
                        dispatchEvent(latestController, node.id, NvContextMenuTables.ContextMenu.Event.DID_OPEN)
                    }
                }
            }
        } else {
            semanticsMod
        }

        Box(modifier = triggerMod) {
            children()

            DropdownMenu(
                expanded = expanded,
                onDismissRequest = {
                    expanded = false
                    submenuPath.clear()
                    dispatchEvent(controller, node.id, NvContextMenuTables.ContextMenu.Event.WILL_CLOSE)
                    dispatchEvent(controller, node.id, NvContextMenuTables.ContextMenu.Event.DID_CLOSE)
                },
            ) {
                if (submenuPath.isNotEmpty()) {
                    DropdownMenuItem(
                        text = { Text("\u2039 Back", fontWeight = FontWeight.SemiBold) },
                        onClick = { submenuPath.removeAt(submenuPath.lastIndex) },
                    )
                    HorizontalDivider()
                } else if (snap.spec.title.isNotEmpty()) {
                    Text(
                        text = snap.spec.title,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.SemiBold,
                        color = subtitleColor,
                        modifier = Modifier.padding(horizontal = padX, vertical = padY),
                    )
                }

                val activeItems = resolveLevel(snap.spec.items, snap.deferred, submenuPath)
                RenderMenuItems(
                    items = activeItems,
                    deferred = snap.deferred,
                    destructiveColor = destructiveColor,
                    subtitleColor = subtitleColor,
                    padX = padX,
                    padY = padY,
                    depth = 0,
                    visitedDeferred = emptySet(),
                    onAction = { item ->
                        dispatchEvent(controller, node.id, NvContextMenuTables.ContextMenu.Event.ACTION, item.id)
                        if (!item.keepsMenuPresented()) {
                            expanded = false
                            submenuPath.clear()
                            dispatchEvent(controller, node.id, NvContextMenuTables.ContextMenu.Event.WILL_CLOSE)
                            dispatchEvent(controller, node.id, NvContextMenuTables.ContextMenu.Event.DID_CLOSE)
                        }
                    },
                    onEnterSubmenu = { subId -> submenuPath.add(subId) },
                )
            }

            if (expanded && snap.spec.accessories.isNotEmpty()) {
                val accessories = snap.spec.accessories
                val accessorySizesPx = accessories.map { acc ->
                    val accNode = controller.scene[acc.nodeId]
                    val w = if (accNode != null && accNode.width > 0f) accNode.width * densityPx else 0f
                    val h = if (accNode != null && accNode.height > 0f) accNode.height * densityPx else 0f
                    AccessoryPlacement.Size(w, h)
                }
                val estMenuW = ContextMenuModel.minWidthDp() * densityPx
                val estMenuH = AccessoryPlacement.estimateMenuHeightDp(snap.spec.items, snap.spec.title) * densityPx
                accessories.forEachIndexed { index, acc ->
                    key(acc.nodeId) {
                    val positionProvider = remember(accessories, accessorySizesPx, index, densityPx, estMenuW, estMenuH) {
                        object : PopupPositionProvider {
                            override fun calculatePosition(
                                anchorBounds: IntRect,
                                windowSize: IntSize,
                                layoutDirection: LayoutDirection,
                                popupContentSize: IntSize,
                            ): IntOffset {
                                val resolvedSizes = accessorySizesPx.toMutableList()
                                if (popupContentSize.width > 0 && popupContentSize.height > 0) {
                                    resolvedSizes[index] = AccessoryPlacement.Size(
                                        popupContentSize.width.toFloat(),
                                        popupContentSize.height.toFloat(),
                                    )
                                }
                                val previewRect = AccessoryPlacement.Rect(
                                    anchorBounds.left.toFloat(),
                                    anchorBounds.top.toFloat(),
                                    anchorBounds.width.toFloat(),
                                    anchorBounds.height.toFloat(),
                                )
                                val menuRect = AccessoryPlacement.Rect(
                                    anchorBounds.left.toFloat(),
                                    anchorBounds.bottom.toFloat(),
                                    estMenuW,
                                    estMenuH,
                                )
                                val viewport = AccessoryPlacement.Rect(
                                    0f,
                                    0f,
                                    windowSize.width.toFloat(),
                                    windowSize.height.toFloat(),
                                )
                                val placed = AccessoryPlacement.place(
                                    accessories,
                                    resolvedSizes,
                                    previewRect,
                                    menuRect,
                                    viewport,
                                    ContextMenuModel.viewportMarginDp(),
                                    layoutDirection == LayoutDirection.Rtl,
                                    densityPx,
                                )
                                val r = placed[index]
                                return IntOffset(r.x.roundToInt(), r.y.roundToInt())
                            }
                        }
                    }
                    val popupProperties = if (acc.interactive) {
                        PopupProperties(
                            focusable = false,
                            dismissOnBackPress = false,
                            dismissOnClickOutside = false,
                            clippingEnabled = false,
                        )
                    } else {
                        PopupProperties(
                            flags = WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                                WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE or
                                WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
                            inheritSecurePolicy = true,
                            dismissOnBackPress = false,
                            dismissOnClickOutside = false,
                            excludeFromSystemGesture = true,
                            usePlatformDefaultWidth = false,
                        )
                    }
                    Popup(
                        popupPositionProvider = positionProvider,
                        properties = popupProperties,
                    ) {
                        NvNodeSubtree(
                            controller = controller,
                            nodeId = acc.nodeId,
                            parentVisible = true,
                            parentDisabled = !acc.interactive,
                            forceRootOpaque = true,
                        )
                    }
                    }
                }
            }
        }
    }

    @Composable
    private fun RenderMenuItems(
        items: List<ContextMenuModel.MenuItem>,
        deferred: ContextMenuModel.Deferred,
        destructiveColor: Color,
        subtitleColor: Color,
        padX: androidx.compose.ui.unit.Dp,
        padY: androidx.compose.ui.unit.Dp,
        depth: Int,
        visitedDeferred: Set<Int>,
        onAction: (ContextMenuModel.MenuItem) -> Unit,
        onEnterSubmenu: (Int) -> Unit,
    ) {
        if (depth > ContextMenuModel.MAX_DEPTH) return
        items.forEach { item ->
            when (item.kind) {
                ContextMenuModel.KIND_SEPARATOR -> HorizontalDivider()
                ContextMenuModel.KIND_DEFERRED -> {
                    if (item.id !in visitedDeferred) {
                        val resolved = deferred.entries[item.id]
                        if (resolved != null) {
                            RenderMenuItems(
                                items = resolved,
                                deferred = deferred,
                                destructiveColor = destructiveColor,
                                subtitleColor = subtitleColor,
                                padX = padX,
                                padY = padY,
                                depth = depth + 1,
                                visitedDeferred = visitedDeferred + item.id,
                                onAction = onAction,
                                onEnterSubmenu = onEnterSubmenu,
                            )
                        } else {
                            DropdownMenuItem(
                                text = { Text("Loading\u2026", color = subtitleColor) },
                                enabled = false,
                                onClick = {},
                            )
                        }
                    }
                }
                ContextMenuModel.KIND_ACTION -> {
                    if (!item.isHidden()) {
                        val fg = if (item.isDestructive()) destructiveColor else Color.Unspecified
                        DropdownMenuItem(
                            text = {
                                Column {
                                    Text(item.title, color = fg, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    if (item.subtitle.isNotEmpty()) {
                                        Text(
                                            item.subtitle,
                                            color = subtitleColor,
                                            fontSize = 12.sp,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                    }
                                }
                            },
                            enabled = !item.isDisabled(),
                            leadingIcon = when (item.state) {
                                ContextMenuModel.STATE_ON -> ({ Text("\u2713", color = fg) })
                                ContextMenuModel.STATE_MIXED -> ({ Text("\u2212", color = fg) })
                                else -> null
                            },
                            onClick = { onAction(item) },
                        )
                    }
                }
                ContextMenuModel.KIND_SUBMENU -> {
                    if (item.isDisplayInline()) {
                        HorizontalDivider()
                        if (item.title.isNotEmpty()) {
                            Text(
                                text = item.title,
                                fontSize = 11.sp,
                                fontWeight = FontWeight.SemiBold,
                                color = subtitleColor,
                                modifier = Modifier.padding(horizontal = padX, vertical = padY),
                            )
                        }
                        RenderMenuItems(
                            items = item.children,
                            deferred = deferred,
                            destructiveColor = destructiveColor,
                            subtitleColor = subtitleColor,
                            padX = padX,
                            padY = padY,
                            depth = depth + 1,
                            visitedDeferred = visitedDeferred,
                            onAction = onAction,
                            onEnterSubmenu = onEnterSubmenu,
                        )
                        HorizontalDivider()
                    } else {
                        val fg = if (item.isDestructive()) destructiveColor else Color.Unspecified
                        DropdownMenuItem(
                            text = { Text(item.title, color = fg, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                            trailingIcon = { Text("\u25B8", color = fg) },
                            onClick = { onEnterSubmenu(item.id) },
                        )
                    }
                }
            }
        }
    }

    private companion object {
        fun dispatchEvent(controller: NvSurfaceController, nodeId: Int, eventId: Int, p0: Int = 0) {
            controller.sendTableEvent(
                tableKey = NvContextMenuTables.ContextMenu.KEY,
                eventId = eventId,
                nodeId = nodeId,
                p0 = p0,
            )
        }

        fun emitPendingDeferred(
            controller: NvSurfaceController,
            nodeId: Int,
            items: List<ContextMenuModel.MenuItem>,
            deferred: ContextMenuModel.Deferred,
            depth: Int,
            emitted: MutableSet<Int>,
        ) {
            if (depth > ContextMenuModel.MAX_DEPTH) return
            for (it in items) {
                if (it.kind == ContextMenuModel.KIND_DEFERRED && !deferred.entries.containsKey(it.id)) {
                    if (emitted.add(it.id)) {
                        dispatchEvent(controller, nodeId, NvContextMenuTables.ContextMenu.Event.DEFERRED_REQUEST, it.id)
                    }
                } else if (it.kind == ContextMenuModel.KIND_SUBMENU) {
                    emitPendingDeferred(controller, nodeId, it.children, deferred, depth + 1, emitted)
                }
            }
        }

        fun resolveLevel(
            root: List<ContextMenuModel.MenuItem>,
            deferred: ContextMenuModel.Deferred,
            path: List<Int>,
        ): List<ContextMenuModel.MenuItem> {
            var cur = root
            for (subId in path) {
                val found = findSubmenu(cur, deferred, subId, 0, mutableSetOf()) ?: break
                cur = found
            }
            return cur
        }

        fun findSubmenu(
            items: List<ContextMenuModel.MenuItem>,
            deferred: ContextMenuModel.Deferred,
            targetId: Int,
            depth: Int,
            visited: MutableSet<Int>,
        ): List<ContextMenuModel.MenuItem>? {
            if (depth > ContextMenuModel.MAX_DEPTH) return null
            for (it in items) {
                if (it.kind == ContextMenuModel.KIND_SUBMENU) {
                    if (it.id == targetId) return it.children
                    if (it.isDisplayInline()) {
                        val nested = findSubmenu(it.children, deferred, targetId, depth + 1, visited)
                        if (nested != null) return nested
                    }
                } else if (it.kind == ContextMenuModel.KIND_DEFERRED && visited.add(it.id)) {
                    val resolved = deferred.entries[it.id]
                    if (resolved != null) {
                        val nested = findSubmenu(resolved, deferred, targetId, depth + 1, visited)
                        if (nested != null) return nested
                    }
                    visited.remove(it.id)
                }
            }
            return null
        }

        fun decodeSpec(resources: NvResourceLookup, resId: Int): ContextMenuModel.Spec {
            if (resId == 0) return ContextMenuModel.Spec.EMPTY
            val res = resources.resource(resId) ?: return ContextMenuModel.Spec.EMPTY
            if (res.kind != NvContextMenuTables.ContextMenu.SPEC_RESOURCE_KIND) return ContextMenuModel.Spec.EMPTY
            return ContextMenuModel.decodeSpec(res.bytes) ?: ContextMenuModel.Spec.EMPTY
        }

        fun decodeDeferred(resources: NvResourceLookup, resId: Int): ContextMenuModel.Deferred {
            if (resId == 0) return ContextMenuModel.Deferred.EMPTY
            val res = resources.resource(resId) ?: return ContextMenuModel.Deferred.EMPTY
            if (res.kind != NvContextMenuTables.ContextMenu.DEFERRED_RESOLUTION_RESOURCE_KIND) {
                return ContextMenuModel.Deferred.EMPTY
            }
            return ContextMenuModel.decodeDeferred(res.bytes) ?: ContextMenuModel.Deferred.EMPTY
        }
    }
}
