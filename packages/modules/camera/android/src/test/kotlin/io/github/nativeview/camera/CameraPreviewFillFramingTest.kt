package io.github.nativeview.camera

import android.os.Build
import androidx.camera.view.PreviewView
import io.github.nativeview.camera.generated.NvCameraTables.Values.CameraResizeMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** Verifies mismatched aspect-ratio `ImageFit.FILL` routing on [NvCameraPreviewView]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class CameraPreviewFillFramingTest {

    @Test
    fun fillFitRoutesThroughFitCenterAndNonUniformScaleInsteadOfFillCenterCrop() {
        val context = RuntimeEnvironment.getApplication()
        val host = AndroidCameraHost(context)
        try {
            val view = NvCameraPreviewView(context)
            // 1920x1080 (16:9) stream inside a 400x400 (1:1) box: FILL must stretch vertically by 16/9,
            // NOT use PreviewView.ScaleType.FILL_CENTER (which crops horizontally).
            // Seed stream dimensions AFTER `bind(sessionId = 0)` since session-0 unbind clears dims.
            view.bind(host, CameraPreviewSpec(sessionId = 0, fit = CameraResizeMode.FILL))
            view.updateStreamDimensions(1920, 1080)
            view.layout(0, 0, 400, 400)

            assertEquals(PreviewView.ScaleType.FIT_CENTER, view.previewView.scaleType)
            assertEquals(400, view.previewView.width)
            assertEquals(400, view.previewView.height)
            assertEquals(1.0f, view.previewView.scaleX, 0.01f)
            assertEquals(1920f / 1080f, view.previewView.scaleY, 0.02f)

            // Switching back to plain COVER restores identity scale and hardware FILL_CENTER.
            view.bind(host, CameraPreviewSpec(sessionId = 0, fit = CameraResizeMode.COVER))
            view.updateStreamDimensions(1920, 1080)
            view.layout(0, 0, 400, 400)
            assertEquals(PreviewView.ScaleType.FILL_CENTER, view.previewView.scaleType)
            assertEquals(1.0f, view.previewView.scaleX, 0.001f)
            assertEquals(1.0f, view.previewView.scaleY, 0.001f)

            // Non-centered CONTAIN with ViewBox crop uses FIT_CENTER with uniform scale and bounded clip.
            view.bind(
                host,
                CameraPreviewSpec(
                    sessionId = 0,
                    fit = CameraResizeMode.CONTAIN,
                    positionX = 0f,
                    positionY = 1f,
                    viewX = 0.25f,
                    viewY = 0f,
                    viewW = 0.5f,
                    viewH = 1f,
                ),
            )
            view.updateStreamDimensions(1920, 1080)
            view.layout(0, 0, 400, 400)
            assertEquals(PreviewView.ScaleType.FIT_CENTER, view.previewView.scaleType)
            assertTrue(view.previewView.width > 400)
        } finally {
            host.close()
        }
    }
}
