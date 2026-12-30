package io.github.nativeview.modules.context_menu.compose

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.changedToDown
import androidx.compose.ui.input.pointer.isSecondaryPressed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.Key64
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.context_menu.ContextMenuModel
import io.github.nativeview.modules.context_menu.generated.NvContextMenuTables
import kotlinx.coroutines.withTimeoutOrNull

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
    val colorScheme: Int = NvTables.Values.ColorSchemeHint.AUTO,
) : NvComponentSnapshot

/**
 * Pluggable Jetpack Compose [NvComposeNativeViewComponent] for `nv.context_menu`: wraps
 * [children] with non-intrusive long-press detection (`pointerInput`) and mounts a Material 3
 * [DropdownMenu] supporting nested submenus, compact inline action rows (`SMALL` / `MEDIUM`),
 * `iconColor` tinting, tri-state check indicators, destructive error tint, subtitles, animated
 * stretched accessory popups, and live deferred item updates.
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
            colorScheme = SceneSemantics.effectiveColorScheme(scene, scene.findTable(NvTables.Visual.KEY), nodeIndex),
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

        val hostView = LocalView.current
        val scrub = remember(node.id, hostView) { MenuScrub(hostView) }
        var triggerCoordinates by remember(node.id) { mutableStateOf<LayoutCoordinates?>(null) }

        LaunchedEffect(canOpen) {
            if (!canOpen && expanded) {
                expanded = false
                submenuPath.clear()
                dispatchEvent(latestController, node.id, NvContextMenuTables.ContextMenu.Event.WILL_CLOSE)
                dispatchEvent(latestController, node.id, NvContextMenuTables.ContextMenu.Event.DID_CLOSE)
            }
        }

        // Whatever closed the menu ended the scrub.
        LaunchedEffect(expanded) { if (!expanded) scrub.cancel() }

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

        val isDark = when (snap.colorScheme) {
            NvTables.Values.ColorSchemeHint.DARK -> true
            NvTables.Values.ColorSchemeHint.LIGHT -> false
            else -> isSystemInDarkTheme()
        }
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
            semanticsMod.onGloballyPositioned { triggerCoordinates = it }.pointerInput(node.id) {
                val longPressTimeoutMs = viewConfiguration.longPressTimeoutMillis
                val touchSlopSq = viewConfiguration.touchSlop * viewConfiguration.touchSlop
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                    // A held primary mouse button is a drag or a slow click, not a menu request.
                    if (down.type == PointerType.Mouse && !currentEvent.buttons.isSecondaryPressed) return@awaitEachGesture
                    val downPos = down.position
                    var latest = down
                    val completedBeforeTimeout = withTimeoutOrNull(longPressTimeoutMs) {
                        while (true) {
                            val event = awaitPointerEvent(PointerEventPass.Initial)
                            val change = event.changes.firstOrNull { it.id == down.id } ?: return@withTimeoutOrNull true
                            if (!change.pressed) return@withTimeoutOrNull true
                            latest = change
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
                        scrubUntilReleased(scrub, latestController, latest) { triggerCoordinates?.localToScreen(it) }
                    }
                }
            }
        } else {
            semanticsMod
        }

        Box(modifier = triggerMod) {
            children()

            MenuTheme(scrub, isDark) {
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
                        val back = { submenuPath.removeAt(submenuPath.lastIndex); Unit }
                        val scrubBack = rememberScrubRow(enabled = true, onClick = back)
                        DropdownMenuItem(
                            modifier = scrubBack.modifier,
                            interactionSource = scrubBack.interactions,
                            text = { Text("\u2039 Back", fontWeight = FontWeight.SemiBold) },
                            onClick = back,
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

                    val activeLevel = resolveLevel(snap.spec, snap.deferred, submenuPath)
                    RenderMenuItems(
                        items = activeLevel.items,
                        deferred = snap.deferred,
                        destructiveColor = destructiveColor,
                        subtitleColor = subtitleColor,
                        padX = padX,
                        padY = padY,
                        preferredElementSize = activeLevel.preferredElementSize,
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
                    RenderAccessoryPopups(spec = snap.spec, controller = controller)
                }
            }
        }
    }

    @Composable
    private fun MenuTheme(scrub: MenuScrub, dark: Boolean, content: @Composable () -> Unit) {
        CompositionLocalProvider(LocalMenuScrub provides scrub) {
            val host = MaterialTheme.colorScheme
            val hostDark = host.surface.luminance() < host.onSurface.luminance()
            val colors = if (hostDark == dark) host else remember(dark) {
                if (dark) darkColorScheme() else lightColorScheme()
            }
            // Keep the popup and its remembered scroll state at one composition site.
            MaterialTheme(colorScheme = colors, content = content)
        }
    }

    private data class ResolvedLevel(
        val items: List<ContextMenuModel.MenuItem>,
        val preferredElementSize: Int,
    )

    private companion object {
        /**
         * Follows the contact that opened the menu until it lifts, consuming it: an enclosing scroll
         * container must not take the drag.
         */
        suspend fun AwaitPointerEventScope.scrubUntilReleased(
            scrub: MenuScrub,
            controller: NvSurfaceController,
            down: PointerInputChange,
            toScreen: (Offset) -> Offset?,
        ) {
            scrub.begin(controller.scrubSink, down, toScreen(down.position) ?: return, density)
            try {
                while (true) {
                    val event = awaitPointerEvent(PointerEventPass.Initial)
                    event.changes.firstOrNull { it.id != down.id && it.changedToDown() }?.let(scrub::secondPointer)
                    val change = event.changes.firstOrNull { it.id == down.id } ?: return
                    // Compose reports a cancelled stream as a release that is already consumed.
                    if (change.previousPressed && !change.pressed && change.isConsumed) return
                    val screen = toScreen(change.position) ?: return
                    if (!change.pressed) {
                        change.consume()
                        scrub.up(change, screen)
                        return
                    }
                    if (change.positionChanged()) {
                        change.consume()
                        scrub.move(change, screen)
                    }
                }
            } finally {
                scrub.cancel()
            }
        }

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
            spec: ContextMenuModel.Spec,
            deferred: ContextMenuModel.Deferred,
            path: List<Int>,
        ): ResolvedLevel {
            var cur = ResolvedLevel(spec.items, spec.preferredElementSize)
            for (subId in path) {
                val found = findSubmenu(cur.items, deferred, subId, 0, mutableSetOf()) ?: break
                val nextSize = if (found.preferredElementSize != ContextMenuModel.ELEMENT_SIZE_DEFAULT) {
                    found.preferredElementSize
                } else {
                    cur.preferredElementSize
                }
                cur = ResolvedLevel(found.children, nextSize)
            }
            return cur
        }

        fun findSubmenu(
            items: List<ContextMenuModel.MenuItem>,
            deferred: ContextMenuModel.Deferred,
            targetId: Int,
            depth: Int,
            visited: MutableSet<Int>,
        ): ContextMenuModel.MenuItem? {
            if (depth > ContextMenuModel.MAX_DEPTH) return null
            for (it in items) {
                if (it.kind == ContextMenuModel.KIND_SUBMENU) {
                    if (it.id == targetId) return it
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
