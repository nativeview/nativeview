package io.github.nativeview.compose

import androidx.compose.runtime.Composable

/**
 * Renders the live subtree rooted at scene node [nodeId] positioned at `(0, 0)` within the
 * caller's layout box. When [forceRootOpaque] is `true`, the root node renders at full opacity
 * even if styled off-screen with `opacity: 0`.
 */
@Composable
fun NvNodeSubtree(
    controller: NvSurfaceController,
    nodeId: Int,
    parentVisible: Boolean = true,
    parentDisabled: Boolean = false,
    forceRootOpaque: Boolean = false,
    widthOverrideDp: Float? = null,
    heightOverrideDp: Float? = null,
) {
    val node = controller.scene[nodeId] ?: return
    NvNodeContent(
        scene = controller.scene,
        id = nodeId,
        controller = controller,
        parentVisible = parentVisible,
        overlayBounds = NvOverlay(
            id = nodeId,
            x = 0f,
            y = 0f,
            width = widthOverrideDp ?: node.width,
            height = heightOverrideDp ?: node.height,
            flags = 0,
            layer = 0,
            backdropColor = 0,
        ),
        parentDisabled = parentDisabled,
        forceRootOpaque = forceRootOpaque,
    )
}
