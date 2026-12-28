package io.github.nativeview.compose

import android.graphics.Matrix
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.nativeCanvas
import io.github.nativeview.android.internal.NvTransformMatrix
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.Transform2D
import io.github.nativeview.host.generated.NvTables

/**
 * A node's sealed `nv.transform` ([Transform2D]): 2D + 3D channels, resolved own and enclosing
 * stage perspective (including child-local stage `perspective_origin`), and backface-culling state.
 * `null` means identity.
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
    val ownPerspective: Float = 0f,
    val stagePerspective: Float = 0f,
    val hasStagePerspective: Boolean = false,
    val stageOriginX: Float = 0f,
    val stageOriginY: Float = 0f,
) {
    internal fun toTransform2D(out: Transform2D): Transform2D =
        out.set3D(
            translateX, translateY, scaleX, scaleY, rotateDeg, originX, originY,
            rotateX, rotateY, translateZ, ownPerspective, 0.5f, 0.5f,
            if (preserve3d) NvTables.Values.TransformStyle.PRESERVE3D else NvTables.Values.TransformStyle.FLAT,
            if (backfaceHidden) NvTables.Values.BackfaceVisibility.HIDDEN else NvTables.Values.BackfaceVisibility.VISIBLE,
            skewX, skewY,
        )

    /**
     * Zero-allocation check matching [NvTransformMatrix.isNeeded] && [NvTransformMatrix.purePerspectiveScale].isNaN():
     * true when this transform paints via `drawWithContent` canvas matrix (shear / tilted off-center / dual perspective).
     */
    internal fun usesCanvasMatrix(widthDp: Float, heightDp: Float): Boolean {
        val eps = NvTransformMatrix.NEAR_EYE_EPS
        val skewed = Transform2D.safeSkewDeg(skewX) != 0f || Transform2D.safeSkewDeg(skewY) != 0f
        val hasOps = kotlin.math.abs(translateX) > eps || kotlin.math.abs(translateY) > eps ||
            kotlin.math.abs(translateZ) > eps || kotlin.math.abs(scaleX - 1f) > eps ||
            kotlin.math.abs(scaleY - 1f) > eps || kotlin.math.abs(rotateDeg) > eps ||
            kotlin.math.abs(rotateX) > eps || kotlin.math.abs(rotateY) > eps || skewed
        if (!hasOps) return false
        val ownPersp = ownPerspective.isFinite() && ownPerspective > eps
        val validStage = hasStagePerspective && stagePerspective.isFinite() && stagePerspective > eps
        val has3D = kotlin.math.abs(rotateX) > eps || kotlin.math.abs(rotateY) > eps ||
            kotlin.math.abs(translateZ) > eps || ownPersp || preserve3d || backfaceHidden
        val separable = !skewed &&
            ((kotlin.math.abs(rotateDeg) <= eps && kotlin.math.abs(rotateX) <= eps && kotlin.math.abs(rotateY) <= eps) ||
                scaleX == scaleY)
        val offCenterStage3D = validStage && has3D && (widthDp > 0f || heightDp > 0f) &&
            (kotlin.math.abs(stageOriginX - originX * widthDp) > 1e-3f ||
                kotlin.math.abs(stageOriginY - originY * heightDp) > 1e-3f)
        val needed = skewed || ((ownPersp || validStage) && kotlin.math.abs(translateZ) > eps) ||
            (ownPersp && validStage && has3D) || offCenterStage3D || (!has3D && !separable)
        if (!needed) return false
        val pureScaleIsNaN = (!ownPersp && !validStage) || (ownPersp && validStage) ||
            kotlin.math.abs(translateZ) <= eps || kotlin.math.abs(rotateX) > eps ||
            kotlin.math.abs(rotateY) > eps || !separable
        return pureScaleIsNaN
    }

    companion object {
        /** Node [index]'s published transform, `null` without a row or at identity. */
        fun of(s: SceneReader, t: SceneSemantics.Tables, index: Int): NvTransform? {
            if (s.rowOf(t.transform, index) < 0) return null
            val tf = Transform2D().read(s, t.transform, index)
            if (tf.isIdentity) return null
            val stageOut = FloatArray(3)
            val hasStage = tf.stagePerspectiveOrigin(s, t.transform, index, Transform2D(), stageOut)
            val stagePersp = if (hasStage) stageOut[0] else 0f
            val effPersp = if (tf.hasPerspective()) tf.perspective else stagePersp
            val culled = tf.isBackfaceCulled(s, t.transform, index)
            return NvTransform(
                tf.translateX, tf.translateY, tf.scaleX, tf.scaleY, tf.rotateDeg, tf.originX, tf.originY,
                tf.rotateX, tf.rotateY, tf.translateZ, effPersp,
                tf.isPreserve3D, tf.isBackfaceHidden, culled,
                tf.skewX, tf.skewY,
                ownPerspective = tf.perspective,
                stagePerspective = stagePersp,
                hasStagePerspective = hasStage,
                stageOriginX = if (hasStage) stageOut[1] else 0f,
                stageOriginY = if (hasStage) stageOut[2] else 0f,
            )
        }
    }
}

/**
 * Paints [transform] over the node's box and descendants: with Compose `graphicsLayer` where
 * expressible (including exact pure `translate_z` under own or stage perspective with arbitrary
 * `perspective_origin`, giving full Compose hit-test bounds for self and descendants), or with
 * the shared [NvTransformMatrix] via `drawWithContent` for shear / tilted off-center perspective.
 */
internal fun Modifier.nvTransform(
    transform: NvTransform?,
    widthDp: Float = 0f,
    heightDp: Float = 0f,
    density: Float,
): Modifier {
    if (transform == null) return this
    val tf = transform.toTransform2D(Transform2D())
    if (!tf.hasTransformOps()) return this
    if (NvTransformMatrix.isNeeded(
            tf, transform.stagePerspective, transform.hasStagePerspective,
            transform.stageOriginX, transform.stageOriginY, widthDp, heightDp,
        )
    ) {
        val pureScale = NvTransformMatrix.purePerspectiveScale(tf, transform.stagePerspective, transform.hasStagePerspective)
        if (!pureScale.isNaN()) {
            val oxDp = transform.originX * widthDp
            val oyDp = transform.originY * heightDp
            val shiftX = if (transform.hasStagePerspective) (pureScale - 1f) * (oxDp - transform.stageOriginX) else 0f
            val shiftY = if (transform.hasStagePerspective) (pureScale - 1f) * (oyDp - transform.stageOriginY) else 0f
            return graphicsLayer {
                translationX = (transform.translateX * pureScale + shiftX) * density
                translationY = (transform.translateY * pureScale + shiftY) * density
                scaleX = transform.scaleX * pureScale
                scaleY = transform.scaleY * pureScale
                rotationZ = transform.rotateDeg
                transformOrigin = TransformOrigin(transform.originX, transform.originY)
            }
        }
        val resolver = NvTransformMatrix()
        var matrix: Matrix? = null
        var matrixSize = Size.Unspecified
        return drawWithContent {
            val m = matrix?.takeIf { matrixSize == size }
                ?: resolver.resolve(
                    tf, transform.stagePerspective, transform.hasStagePerspective,
                    transform.stageOriginX, transform.stageOriginY, size.width, size.height, density,
                ).also { matrix = it; matrixSize = size }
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
