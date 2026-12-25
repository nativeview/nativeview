package io.github.nativeview.compose

import android.graphics.Matrix
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.nativeCanvas
import io.github.nativeview.android.internal.NvTransformMatrix
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.Transform2D
import io.github.nativeview.host.generated.NvTables

/**
 * A node's sealed `nv.transform` ([Transform2D]): 2D + 3D channels, resolved perspective (own or
 * inherited from an enclosing perspective stage), and backface-culling state. `null` means identity.
 */
@Immutable
data class NvTransform(
    val translateX: Float,
    val translateY: Float,
    val scaleX: Float,
    val scaleY: Float,
    val rotateDeg: Float,
    val originX: Float,
    val originY: Float,
    val rotateX: Float = 0f,
    val rotateY: Float = 0f,
    val translateZ: Float = 0f,
    val perspective: Float = 0f,
    val preserve3d: Boolean = false,
    val backfaceHidden: Boolean = false,
    val backfaceCulled: Boolean = false,
    val skewX: Float = 0f,
    val skewY: Float = 0f,
) {
    internal fun toTransform2D(out: Transform2D): Transform2D =
        out.set3D(
            translateX, translateY, scaleX, scaleY, rotateDeg, originX, originY,
            rotateX, rotateY, translateZ, perspective, 0.5f, 0.5f,
            if (preserve3d) NvTables.Values.TransformStyle.PRESERVE3D else NvTables.Values.TransformStyle.FLAT,
            if (backfaceHidden) NvTables.Values.BackfaceVisibility.HIDDEN else NvTables.Values.BackfaceVisibility.VISIBLE,
            skewX, skewY,
        )

    companion object {
        /** Node [index]'s published transform, `null` without a row or at identity. */
        fun of(s: SceneReader, t: SceneSemantics.Tables, index: Int): NvTransform? {
            if (s.rowOf(t.transform, index) < 0) return null
            val tf = Transform2D().read(s, t.transform, index)
            if (tf.isIdentity) return null
            val effPersp = tf.effectivePerspective(s, t.transform, index)
            val culled = tf.isBackfaceCulled(s, t.transform, index)
            return NvTransform(
                tf.translateX, tf.translateY, tf.scaleX, tf.scaleY, tf.rotateDeg, tf.originX, tf.originY,
                tf.rotateX, tf.rotateY, tf.translateZ, effPersp,
                tf.isPreserve3D, tf.isBackfaceHidden, culled,
                tf.skewX, tf.skewY,
            )
        }
    }
}

/**
 * Paints [transform] over the node's box and descendants: with layer properties, or with the shared
 * [NvTransformMatrix] where those cannot express it.
 */
internal fun Modifier.nvTransform(transform: NvTransform?, density: Float): Modifier {
    if (transform == null) return this
    val tf = transform.toTransform2D(Transform2D())
    if (!tf.hasTransformOps()) return this
    if (NvTransformMatrix.isNeeded(tf)) {
        val resolver = NvTransformMatrix()
        var matrix: Matrix? = null
        var matrixSize = Size.Unspecified
        return drawWithContent {
            val m = matrix?.takeIf { matrixSize == size }
                ?: resolver.resolve(tf, transform.perspective, size.width, size.height, density).also { matrix = it; matrixSize = size }
            val canvas = drawContext.canvas.nativeCanvas
            val saved = canvas.save()
            canvas.concat(m)
            drawContent()
            canvas.restoreToCount(saved)
        }
    }
    val camera = NvTransformMatrix.cameraDistance(tf, transform.perspective, density)
    return graphicsLayer {
        translationX = transform.translateX * density
        translationY = transform.translateY * density
        scaleX = transform.scaleX
        scaleY = transform.scaleY
        rotationX = transform.rotateX
        rotationY = transform.rotateY
        rotationZ = transform.rotateDeg
        if (camera > 0f) cameraDistance = camera
        transformOrigin = TransformOrigin(transform.originX, transform.originY)
    }
}
