package io.github.nativeview.compose

import androidx.compose.runtime.Immutable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.Matrix
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.graphicsLayer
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
) {
    internal fun toTransform2D(out: Transform2D): Transform2D =
        out.set3D(
            translateX, translateY, scaleX, scaleY, rotateDeg, originX, originY,
            rotateX, rotateY, translateZ, perspective, 0.5f, 0.5f,
            if (preserve3d) NvTables.Values.TransformStyle.PRESERVE3D else NvTables.Values.TransformStyle.FLAT,
            if (backfaceHidden) NvTables.Values.BackfaceVisibility.HIDDEN else NvTables.Values.BackfaceVisibility.VISIBLE,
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
            )
        }
    }
}

/**
 * Paints [transform] over the node's box and descendants via `graphicsLayer` (native 2D/3D
 * rotations, `cameraDistance` perspective, and `TransformOrigin`), falling back to an exact 2D
 * canvas matrix for non-uniform scale + rotation shears.
 */
internal fun Modifier.nvTransform(transform: NvTransform?, density: Float): Modifier {
    if (transform == null) return this
    val tf = transform.toTransform2D(Transform2D())
    if (!tf.hasTransformOps()) return this
    if (tf.has3D() || tf.isRotateScaleSeparable) {
        return graphicsLayer {
            translationX = transform.translateX * density
            translationY = transform.translateY * density
            scaleX = transform.scaleX
            scaleY = transform.scaleY
            rotationX = transform.rotateX
            rotationY = transform.rotateY
            rotationZ = transform.rotateDeg
            if (transform.perspective > 1e-6f) {
                cameraDistance = (transform.perspective * density / 72f).coerceAtLeast(1f)
            } else if (transform.rotateX != 0f || transform.rotateY != 0f) {
                cameraDistance = 1e4f * density
            }
            transformOrigin = TransformOrigin(transform.originX, transform.originY)
        }
    }
    val m = FloatArray(6)
    val matrix = Matrix()
    return drawWithContent {
        tf.matrix(0f, 0f, size.width / density, size.height / density, m)
        matrix.reset()
        matrix.values[Matrix.ScaleX] = m[0]
        matrix.values[Matrix.SkewY] = m[1]
        matrix.values[Matrix.SkewX] = m[2]
        matrix.values[Matrix.ScaleY] = m[3]
        matrix.values[Matrix.TranslateX] = m[4] * density
        matrix.values[Matrix.TranslateY] = m[5] * density
        withTransform({ transform(matrix) }) { this@drawWithContent.drawContent() }
    }
}
