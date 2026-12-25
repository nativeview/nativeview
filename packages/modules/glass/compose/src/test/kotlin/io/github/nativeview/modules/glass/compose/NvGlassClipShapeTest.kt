package io.github.nativeview.modules.glass.compose

import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvGlassClipShapeTest {
    /** The path of continuous corners, the default, once called itself until the stack was full. */
    @Test
    fun continuousCornersCoverTheBoxWithoutItsCorners() {
        val outline = buildGlassClipShape(16f, continuousCorners = true, density = 2f)
            .createOutline(Size(200f, 120f), LayoutDirection.Ltr, Density(2f)) as Outline.Generic
        assertEquals(Rect(0f, 0f, 200f, 120f), outline.path.getBounds())
        assertFalse(outline.path.isEmpty)
    }
}
