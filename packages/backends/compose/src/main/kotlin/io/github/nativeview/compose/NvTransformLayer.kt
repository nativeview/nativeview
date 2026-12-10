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

/**
 * A node's sealed `nv.transform` ([Transform2D]): dp translations, scale factors, clockwise
 * degrees and a fractional origin. `null` on a node means identity.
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
) {
    internal fun toTransform2D(out: Transform2D): Transform2D =
        out.set(translateX, translateY, scaleX, scaleY, rotateDeg, originX, originY)

    companion object {
        /** Node [index]'s published transform, `null` without a row or at identity. */
        fun of(s: SceneReader, t: SceneSemantics.Tables, index: Int): NvTransform? {
            if (s.rowOf(t.transform, index) < 0) return null
            val tf = Transform2D().read(s, t.transform, index)
            if (tf.isIdentity) return null
            return NvTransform(tf.translateX, tf.translateY, tf.scaleX, tf.scaleY, tf.rotateDeg, tf.originX, tf.originY)
        }
    }
}

/**
 * Paints [transform] over the node's box and descendants with the reference matrix
 * (`T(origin) * T(translate) * S(scale) * R(rotate) * T(-origin)`). A `graphicsLayer` expresses
 * `T * R * S` about its `transformOrigin` (and moves pointer input with the paint); the
 * reference's `S * R` differs only for a non-uniform scale with a rotation (a shear), which is
 * drawn through the exact matrix instead.
 */
internal fun Modifier.nvTransform(transform: NvTransform?, density: Float): Modifier {
    if (transform == null) return this
    val tf = transform.toTransform2D(Transform2D())
    if (tf.isRotateScaleSeparable) {
        return graphicsLayer {
            translationX = transform.translateX * density
            translationY = transform.translateY * density
            scaleX = transform.scaleX
            scaleY = transform.scaleY
            rotationZ = transform.rotateDeg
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
