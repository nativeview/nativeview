package io.github.nativeview.modules.context_menu.compose

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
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
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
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
import io.github.nativeview.host.TableReader
import io.github.nativeview.modules.context_menu.ContextMenuModel
import io.github.nativeview.modules.context_menu.generated.NvContextMenuPolicy
import io.github.nativeview.modules.context_menu.generated.NvContextMenuTables

/** Compose-immutable snapshot of an `nv.context_menu` node captured during `NvSceneCapture`. */
@Immutable
data class NvContextMenuSnapshot(
    val spec: ContextMenuModel.Spec,
    val deferred: ContextMenuModel.Deferred,
    override val resourceId: Int,
    val deferredResourceId: Int,
    val disabled: Boolean,
    val label: String,
) : NvComponentSnapshot

/**
 * Pluggable Jetpack Compose [NvComposeNativeViewComponent] for `nv.context_menu`: wraps
 * [children] with long-press detection and mounts a Material 3 [DropdownMenu] supporting nested
 * submenus, inline sections, tri-state check indicators, destructive error tint, subtitles, and
 * live deferred item updates.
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
        )
    }

    @OptIn(ExperimentalFoundationApi::class)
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
        var expanded by remember(node.id) { mutableStateOf(false) }
        val submenuPath = remember(node.id) { mutableStateListOf<Int>() }
        if ((!enabled || snap.spec.items.isEmpty()) && expanded) {
            expanded = false
            submenuPath.clear()
        }

        val isDark = isSystemInDarkTheme()
        val destructiveColor = Color(Rgba.toArgb(ContextMenuModel.destructiveRgba(isDark)))
        val subtitleColor = Color(
            Rgba.toArgb(
                (if (isDark) NvContextMenuPolicy.CONTEXT_MENU_DARK_SUBTITLE_RGBA
                else NvContextMenuPolicy.CONTEXT_MENU_SUBTITLE_RGBA).toInt(),
            ),
        )

        val triggerMod = if (enabled && snap.spec.items.isNotEmpty()) {
            modifier.combinedClickable(
                onClick = {},
                onLongClick = {
                    submenuPath.clear()
                    dispatchEvent(controller, node.id, NvContextMenuTables.ContextMenu.Event.WILL_OPEN)
                    expanded = true
                    emitPendingDeferred(controller, node.id, snap.spec.items, snap.deferred)
                    dispatchEvent(controller, node.id, NvContextMenuTables.ContextMenu.Event.DID_OPEN)
                },
            )
        } else {
            modifier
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
                        modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                    )
                }

                val activeItems = resolveLevel(snap.spec.items, submenuPath)
                RenderMenuItems(
                    items = activeItems,
                    deferred = snap.deferred,
                    destructiveColor = destructiveColor,
                    subtitleColor = subtitleColor,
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
        }
    }

    @Composable
    private fun RenderMenuItems(
        items: List<ContextMenuModel.MenuItem>,
        deferred: ContextMenuModel.Deferred,
        destructiveColor: Color,
        subtitleColor: Color,
        onAction: (ContextMenuModel.MenuItem) -> Unit,
        onEnterSubmenu: (Int) -> Unit,
    ) {
        items.forEach { item ->
            when (item.kind) {
                ContextMenuModel.KIND_SEPARATOR -> HorizontalDivider()
                ContextMenuModel.KIND_DEFERRED -> {
                    val resolved = deferred.entries[item.id]
                    if (resolved != null) {
                        RenderMenuItems(resolved, deferred, destructiveColor, subtitleColor, onAction, onEnterSubmenu)
                    } else {
                        DropdownMenuItem(
                            text = { Text("Loading\u2026", color = subtitleColor) },
                            enabled = false,
                            onClick = {},
                        )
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
                                modifier = Modifier.padding(horizontal = 12.dp, vertical = 4.dp),
                            )
                        }
                        RenderMenuItems(item.children, deferred, destructiveColor, subtitleColor, onAction, onEnterSubmenu)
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
        ) {
            for (it in items) {
                if (it.kind == ContextMenuModel.KIND_DEFERRED && !deferred.entries.containsKey(it.id)) {
                    dispatchEvent(controller, nodeId, NvContextMenuTables.ContextMenu.Event.DEFERRED_REQUEST, it.id)
                } else if (it.kind == ContextMenuModel.KIND_SUBMENU) {
                    emitPendingDeferred(controller, nodeId, it.children, deferred)
                }
            }
        }

        fun resolveLevel(
            root: List<ContextMenuModel.MenuItem>,
            path: List<Int>,
        ): List<ContextMenuModel.MenuItem> {
            var cur = root
            for (subId in path) {
                val found = findSubmenu(cur, subId) ?: break
                cur = found
            }
            return cur
        }

        fun findSubmenu(items: List<ContextMenuModel.MenuItem>, targetId: Int): List<ContextMenuModel.MenuItem>? {
            for (it in items) {
                if (it.kind == ContextMenuModel.KIND_SUBMENU) {
                    if (it.id == targetId) return it.children
                    if (it.isDisplayInline()) {
                        val nested = findSubmenu(it.children, targetId)
                        if (nested != null) return nested
                    }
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
