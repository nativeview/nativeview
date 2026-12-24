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
 * Paints [transform] over the node's box and descendants via `graphicsLayer` (native 2D/3D
 * rotations, `cameraDistance` perspective, and `TransformOrigin`), falling back to an exact
 * canvas matrix for skews or non-uniform scale + rotation shears.
 */
internal fun Modifier.nvTransform(transform: NvTransform?, density: Float): Modifier {
    if (transform == null) return this
    val tf = transform.toTransform2D(Transform2D())
    if (!tf.hasTransformOps()) return this
    val hasSkew = kotlin.math.abs(Transform2D.safeSkewDeg(transform.skewX)) > 1e-6f ||
        kotlin.math.abs(Transform2D.safeSkewDeg(transform.skewY)) > 1e-6f
    if ((tf.has3D() && !hasSkew) || tf.isRotateScaleSeparable) {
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
    val m16 = FloatArray(16)
    val matrix = Matrix()
    return drawWithContent {
        matrix.reset()
        if (tf.has3D()) {
            tf.matrix3D(0f, 0f, size.width / density, size.height / density, m16)
            for (k in 0 until 16) matrix.values[k] = m16[k]
            matrix.values[Matrix.TranslateX] *= density
            matrix.values[Matrix.TranslateY] *= density
            matrix.values[Matrix.Perspective0] /= density
            matrix.values[Matrix.Perspective1] /= density
            // AndroidCanvas.concat(Matrix) asserts Z row & column are identity; flatten Z for the
            // z = 0 plane while preserving the 2D projective homography entries.
            matrix.values[2] = 0f
            matrix.values[6] = 0f
            matrix.values[8] = 0f
            matrix.values[9] = 0f
            matrix.values[10] = 1f
            matrix.values[11] = 0f
            matrix.values[14] = 0f
        } else {
            tf.matrix(0f, 0f, size.width / density, size.height / density, m)
            matrix.values[Matrix.ScaleX] = m[0]
            matrix.values[Matrix.SkewY] = m[1]
            matrix.values[Matrix.SkewX] = m[2]
            matrix.values[Matrix.ScaleY] = m[3]
            matrix.values[Matrix.TranslateX] = m[4] * density
            matrix.values[Matrix.TranslateY] = m[5] * density
        }
        withTransform({ transform(matrix) }) { this@drawWithContent.drawContent() }
    }
}
