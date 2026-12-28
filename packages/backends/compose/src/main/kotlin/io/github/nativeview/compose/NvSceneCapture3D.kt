package io.github.nativeview.compose

import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SceneSemantics

/**
 * Incremental 3D-context descendant refresh extracted from [NvSceneCapture] to keep capture lean.
 * Walks through `display: contents` intermediaries and nested `preserve-3d` chains whenever a stage
 * adds/removes perspective (`0 -> 800` or `800 -> 0`), changes `perspective_origin`, moves/resizes,
 * or toggles `preserve-3d`, including children that moved on the same incremental frame.
 */
internal object NvSceneCapture3D {
    fun is3DContext(n: NvNode?): Boolean =
        n?.transform?.let { it.preserve3d || it.ownPerspective > 1e-6f } == true

    fun refreshDescendants(
        s: SceneReader,
        t: SceneSemantics.Tables,
        into: NvSceneState,
        rebuilt: MutableSet<Int>,
        had3D: Set<Int>,
        movedOnly: Set<Int>,
        rebuildNode: (Int, NvNode?) -> NvNode,
    ) {
        val root = SceneSemantics.ROOT_INDEX
        val queue = ArrayDeque<Int>()
        val queued = HashSet<Int>()
        for (parentId in rebuilt) {
            if ((parentId in had3D || is3DContext(into[parentId])) && queued.add(parentId)) {
                queue.addLast(parentId)
            }
        }
        val visited = HashSet<Int>()
        while (queue.isNotEmpty()) {
            val parentId = queue.removeFirst()
            val parent = into[parentId] ?: continue
            for (cid in parent.children) {
                if (!visited.add(cid)) continue
                val ci = s.resolve(cid)
                if (ci <= root || s.isInline(ci) || SceneSemantics.isHoisted(s, ci)) continue
                val prevChild = into[cid]
                val childWas3D = is3DContext(prevChild)
                val nextChild = if (cid !in rebuilt || cid in movedOnly) {
                    rebuildNode(ci, prevChild).also {
                        into.put(it)
                        rebuilt.add(cid)
                    }
                } else {
                    prevChild
                }
                if ((childWas3D || is3DContext(nextChild) || SceneSemantics.displayContents(s, ci)) && queued.add(cid)) {
                    queue.addLast(cid)
                }
            }
        }
    }
}
