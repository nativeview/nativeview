package io.github.nativeview.modules.context_menu.compose

import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.nativeview.host.Rgba
import io.github.nativeview.modules.context_menu.ContextMenuModel

internal fun resolveItemIconColor(item: ContextMenuModel.MenuItem, destructiveColor: Color): Color? {
    val packed = item.iconColor
    if (packed != null) return Color(Rgba.toArgb(packed))
    return if (item.isDestructive()) destructiveColor else null
}

internal fun iconGlyphFor(name: String): String = when (name) {
    "pin", "pin.fill" -> "\u2316"
    "doc.on.doc", "copy", "content_copy" -> "\u2750"
    "square.and.arrow.up", "share" -> "\u2197"
    "list.bullet", "list" -> "\u2261"
    "link" -> "\u221E"
    "doc.text", "document", "description" -> "\u25A4"
    "clock", "schedule", "history" -> "\u25F7"
    "trash", "trash.fill", "delete" -> "\u232B"
    "star", "star.fill" -> "\u2605"
    "heart", "heart.fill" -> "\u2665"
    "pencil", "edit" -> "\u270E"
    "plus", "add" -> "\uFF0B"
    "minus", "remove" -> "\u2212"
    "magnifyingglass", "search" -> "\u2315"
    "gear", "gearshape", "settings" -> "\u2699"
    "info.circle", "info" -> "\u24D8"
    "checkmark", "check" -> "\u2713"
    "xmark", "close" -> "\u2715"
    "bookmark", "bookmark.fill" -> "\u2691"
    "scissors", "cut" -> "\u2702"
    else -> "\u2022"
}

@Composable
internal fun MenuItemIcon(iconName: String, tint: Color?, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val resId = remember(context, iconName) {
        val res = context.resources
        val pkg = context.packageName
        val exact = res.getIdentifier(iconName, "drawable", pkg)
        if (exact != 0) {
            exact
        } else {
            val normalized = iconName.replace('.', '_').replace('-', '_')
            if (normalized != iconName) res.getIdentifier(normalized, "drawable", pkg) else 0
        }
    }
    if (resId != 0) {
        Icon(
            painter = painterResource(id = resId),
            contentDescription = null,
            tint = tint ?: LocalContentColor.current,
            modifier = modifier.size(18.dp),
        )
    } else {
        Text(
            text = iconGlyphFor(iconName),
            color = tint ?: Color.Unspecified,
            fontSize = 15.sp,
            fontWeight = FontWeight.Medium,
            modifier = modifier,
        )
    }
}

@Composable
internal fun RenderMenuItems(
    items: List<ContextMenuModel.MenuItem>,
    deferred: ContextMenuModel.Deferred,
    destructiveColor: Color,
    subtitleColor: Color,
    padX: Dp,
    padY: Dp,
    preferredElementSize: Int,
    depth: Int,
    visitedDeferred: Set<Int>,
    onAction: (ContextMenuModel.MenuItem) -> Unit,
    onEnterSubmenu: (Int) -> Unit,
) {
    if (depth > ContextMenuModel.MAX_DEPTH) return
    val useGrid = preferredElementSize == ContextMenuModel.ELEMENT_SIZE_SMALL ||
        preferredElementSize == ContextMenuModel.ELEMENT_SIZE_MEDIUM
    if (useGrid) {
        RenderCompactAwareItems(
            items = items,
            deferred = deferred,
            destructiveColor = destructiveColor,
            subtitleColor = subtitleColor,
            padX = padX,
            padY = padY,
            elementSize = preferredElementSize,
            depth = depth,
            visitedDeferred = visitedDeferred,
            onAction = onAction,
            onEnterSubmenu = onEnterSubmenu,
        )
        return
    }
    items.forEach { item ->
        RenderSingleMenuItem(
            item = item,
            deferred = deferred,
            destructiveColor = destructiveColor,
            subtitleColor = subtitleColor,
            padX = padX,
            padY = padY,
            inheritedSize = preferredElementSize,
            depth = depth,
            visitedDeferred = visitedDeferred,
            onAction = onAction,
            onEnterSubmenu = onEnterSubmenu,
        )
    }
}

@Composable
private fun RenderCompactAwareItems(
    items: List<ContextMenuModel.MenuItem>,
    deferred: ContextMenuModel.Deferred,
    destructiveColor: Color,
    subtitleColor: Color,
    padX: Dp,
    padY: Dp,
    elementSize: Int,
    depth: Int,
    visitedDeferred: Set<Int>,
    onAction: (ContextMenuModel.MenuItem) -> Unit,
    onEnterSubmenu: (Int) -> Unit,
) {
    val actionBatch = mutableListOf<ContextMenuModel.MenuItem>()

    @Composable
    fun flushBatch() {
        if (actionBatch.isEmpty()) return
        val snapshot = actionBatch.toList()
        actionBatch.clear()
        val columns = if (elementSize == ContextMenuModel.ELEMENT_SIZE_SMALL) 4 else 2
        val rows = snapshot.chunked(columns)
        rows.forEach { rowItems ->
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = padX, vertical = 3.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                rowItems.forEach { action ->
                    CompactActionTile(
                        item = action,
                        compact = elementSize == ContextMenuModel.ELEMENT_SIZE_SMALL,
                        destructiveColor = destructiveColor,
                        subtitleColor = subtitleColor,
                        modifier = Modifier.weight(1f),
                        onClick = { onAction(action) },
                    )
                }
                if (elementSize == ContextMenuModel.ELEMENT_SIZE_MEDIUM && rowItems.size < columns) {
                    repeat(columns - rowItems.size) {
                        Spacer(modifier = Modifier.weight(1f))
                    }
                }
            }
        }
    }

    items.forEach { item ->
        if (item.kind == ContextMenuModel.KIND_ACTION) {
            if (!item.isHidden()) actionBatch.add(item)
        } else if (item.kind == ContextMenuModel.KIND_DEFERRED &&
            item.id !in visitedDeferred &&
            deferred.entries.containsKey(item.id)
        ) {
            val resolved = deferred.entries[item.id].orEmpty()
            resolved.forEach { child ->
                if (child.kind == ContextMenuModel.KIND_ACTION && !child.isHidden()) {
                    actionBatch.add(child)
                } else {
                    flushBatch()
                    RenderSingleMenuItem(
                        item = child,
                        deferred = deferred,
                        destructiveColor = destructiveColor,
                        subtitleColor = subtitleColor,
                        padX = padX,
                        padY = padY,
                        inheritedSize = elementSize,
                        depth = depth + 1,
                        visitedDeferred = visitedDeferred + item.id,
                        onAction = onAction,
                        onEnterSubmenu = onEnterSubmenu,
                    )
                }
            }
        } else {
            flushBatch()
            RenderSingleMenuItem(
                item = item,
                deferred = deferred,
                destructiveColor = destructiveColor,
                subtitleColor = subtitleColor,
                padX = padX,
                padY = padY,
                inheritedSize = elementSize,
                depth = depth,
                visitedDeferred = visitedDeferred,
                onAction = onAction,
                onEnterSubmenu = onEnterSubmenu,
            )
        }
    }
    flushBatch()
}

@Composable
private fun CompactActionTile(
    item: ContextMenuModel.MenuItem,
    compact: Boolean,
    destructiveColor: Color,
    subtitleColor: Color,
    modifier: Modifier,
    onClick: () -> Unit,
) {
    val fg = if (item.isDestructive()) destructiveColor else Color.Unspecified
    val iconTint = resolveItemIconColor(item, destructiveColor)
    val enabled = !item.isDisabled()
    val scrub = rememberScrubRow(enabled, onClick)
    val tileMod = modifier
        .then(scrub.modifier)
        .clip(RoundedCornerShape(8.dp))
        .clickable(
            interactionSource = scrub.interactions,
            indication = LocalIndication.current,
            enabled = enabled,
            onClick = onClick,
        )
        .alpha(if (enabled) 1f else ContextMenuModel.disabledAlpha())
        .heightIn(min = if (compact) 44.dp else 48.dp)
        .padding(horizontal = 6.dp, vertical = 6.dp)

    Column(
        modifier = tileMod,
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        if (item.icon.isNotEmpty()) {
            MenuItemIcon(iconName = item.icon, tint = iconTint)
        } else if (item.state == ContextMenuModel.STATE_ON) {
            Text("\u2713", color = fg, fontSize = 14.sp)
        } else if (item.state == ContextMenuModel.STATE_MIXED) {
            Text("\u2212", color = fg, fontSize = 14.sp)
        }
        val label = if (item.icon.isNotEmpty() && item.state == ContextMenuModel.STATE_ON) {
            "\u2713 ${item.title}"
        } else {
            item.title
        }
        Text(
            text = label,
            color = fg,
            fontSize = if (compact) 11.sp else 12.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            textAlign = TextAlign.Center,
        )
        if (!compact && item.subtitle.isNotEmpty()) {
            Text(
                text = item.subtitle,
                color = subtitleColor,
                fontSize = 10.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                textAlign = TextAlign.Center,
            )
        }
    }
}

@Composable
private fun RenderSingleMenuItem(
    item: ContextMenuModel.MenuItem,
    deferred: ContextMenuModel.Deferred,
    destructiveColor: Color,
    subtitleColor: Color,
    padX: Dp,
    padY: Dp,
    inheritedSize: Int,
    depth: Int,
    visitedDeferred: Set<Int>,
    onAction: (ContextMenuModel.MenuItem) -> Unit,
    onEnterSubmenu: (Int) -> Unit,
) {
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
                        preferredElementSize = inheritedSize,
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
                val iconTint = resolveItemIconColor(item, destructiveColor)
                val hasState = item.state == ContextMenuModel.STATE_ON || item.state == ContextMenuModel.STATE_MIXED
                val hasIcon = item.icon.isNotEmpty()
                val leading: (@Composable () -> Unit)? = when {
                    item.state == ContextMenuModel.STATE_ON -> ({ Text("\u2713", color = fg) })
                    item.state == ContextMenuModel.STATE_MIXED -> ({ Text("\u2212", color = fg) })
                    hasIcon -> ({ MenuItemIcon(iconName = item.icon, tint = iconTint) })
                    else -> null
                }
                val trailing: (@Composable () -> Unit)? =
                    if (hasState && hasIcon) ({ MenuItemIcon(iconName = item.icon, tint = iconTint) }) else null
                val scrub = rememberScrubRow(!item.isDisabled()) { onAction(item) }
                DropdownMenuItem(
                    modifier = scrub.modifier,
                    interactionSource = scrub.interactions,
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
                    leadingIcon = leading,
                    trailingIcon = trailing,
                    onClick = { onAction(item) },
                )
            }
        }
        ContextMenuModel.KIND_SUBMENU -> {
            if (item.isDisplayInline()) {
                val sectionSize = if (item.preferredElementSize != ContextMenuModel.ELEMENT_SIZE_DEFAULT) {
                    item.preferredElementSize
                } else {
                    inheritedSize
                }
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
                    preferredElementSize = sectionSize,
                    depth = depth + 1,
                    visitedDeferred = visitedDeferred,
                    onAction = onAction,
                    onEnterSubmenu = onEnterSubmenu,
                )
                HorizontalDivider()
            } else {
                val fg = if (item.isDestructive()) destructiveColor else Color.Unspecified
                val iconTint = resolveItemIconColor(item, destructiveColor)
                val scrub = rememberScrubRow(enabled = true) { onEnterSubmenu(item.id) }
                DropdownMenuItem(
                    modifier = scrub.modifier,
                    interactionSource = scrub.interactions,
                    text = { Text(item.title, color = fg, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    leadingIcon = if (item.icon.isNotEmpty()) ({ MenuItemIcon(item.icon, iconTint) }) else null,
                    trailingIcon = { Text("\u25B8", color = fg) },
                    onClick = { onEnterSubmenu(item.id) },
                )
            }
        }
    }
}
