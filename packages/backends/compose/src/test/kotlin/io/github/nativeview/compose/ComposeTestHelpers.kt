package io.github.nativeview.compose

import io.github.nativeview.android.TestScene as AndroidTestScene
import io.github.nativeview.android.isEvent as androidIsEvent
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.Key64
import io.github.nativeview.host.generated.NvRuntimeAbi
import java.nio.ByteBuffer
import java.nio.ByteOrder

typealias TestScene = AndroidTestScene

/** Node [id] of the captured state (fails the test when it is absent). */
fun NvSceneState.at(id: Int): NvNode = this[id] ?: error("no node ${Integer.toHexString(id)}")

/** Applies [scene]'s frame to [into] (a fresh state by default) and returns it. */
fun capture(
    scene: TestScene,
    resources: NvResourceLookup,
    into: NvSceneState = NvSceneState(),
    components: NvComposeComponentRegistry = NvComposeComponentRegistry.EMPTY,
): NvSceneState = into.also { NvSceneCapture.capture(scene.reader(), resources, it, components) }

/** True when this `NV0V` v2 batch holds `(table, event)` at [index]. */
fun EventRingReader.isEvent(table: Key64, event: Int, index: Int = 0): Boolean =
    androidIsEvent(table, event, index)

/** Little-endian record words; a `Float` is stored as its bits. */
fun recordOf(vararg words: Number): ByteBuffer {
    val out = ByteBuffer.allocate(words.size * 4).order(ByteOrder.LITTLE_ENDIAN)
    for (w in words) if (w is Float) out.putFloat(w) else out.putInt(w.toInt())
    out.flip()
    return out
}

/** Opaque black that fades out over the outer half of an ellipse (`nv.res.mask_image`). */
fun radialMask(cx: Float = 0.5f, cy: Float = 0.5f, rx: Float = 1f, ry: Float = 1f, mode: Int = NvRuntimeAbi.MASK_MODE_ALPHA): ByteBuffer =
    recordOf(
        NvRuntimeAbi.MASK_IMAGE_TAG_RADIAL or (mode shl 8), cx, cy, rx, ry, 3,
        0f, 0xFF000000.toInt(), 0.5f, 0xFF000000.toInt(), 1f, 0,
    )

/** Physical or logical per-side borders (`nv.res.box_borders`): top, right, bottom, left. */
fun sideBorders(widths: List<Float>, colors: List<Int>, styles: List<Int>, logical: Boolean = false): ByteBuffer {
    var flags = (0xF shl NvRuntimeAbi.BOX_BORDERS_SIDE_WIDTH_SHIFT) or (0xF shl NvRuntimeAbi.BOX_BORDERS_SIDE_COLOR_SHIFT) or
        (0xF shl NvRuntimeAbi.BOX_BORDERS_SIDE_STYLE_SHIFT)
    if (logical) flags = flags or NvRuntimeAbi.BOX_BORDERS_FLAG_LOGICAL_INLINE
    styles.forEachIndexed { i, st ->
        flags = flags or (st shl (NvRuntimeAbi.BOX_BORDERS_STYLE_BITS_SHIFT + i * NvRuntimeAbi.BOX_BORDERS_STYLE_BITS_PER_SIDE))
    }
    return recordOf(flags, *widths.toTypedArray(), *colors.toTypedArray())
}
