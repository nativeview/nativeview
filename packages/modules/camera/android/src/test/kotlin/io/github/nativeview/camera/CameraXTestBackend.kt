package io.github.nativeview.camera

import android.content.Context
import androidx.camera.core.Camera
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.core.UseCase
import androidx.camera.lifecycle.ProcessCameraProvider
import java.util.concurrent.Executor

/** Simulates the CameraX unbind boundary, including a separate restoration attempt on failure. */
internal class CameraXTestBackend(
    private val openCamera: (CameraXBindSpec) -> Camera? = { null },
) : CameraXBindBackend {
    var failProvider = false
    var failBeforeUnbind = false
    var failAfterUnbind = false
    var failRestore = false
    val bindHistory = ArrayList<String>()

    override fun requestProvider(
        appContext: Context,
        executor: Executor,
        onReady: (ProcessCameraProvider?) -> Unit,
        onError: (Throwable) -> Unit,
    ) {
        if (failProvider) onError(RuntimeException("provider unavailable")) else onReady(null)
    }

    override fun bindUseCases(
        provider: ProcessCameraProvider?,
        appContext: Context,
        mainExecutor: Executor,
        spec: CameraXBindSpec,
        surfaceProvider: Preview.SurfaceProvider?,
        frameCallback: CameraFrameCallback?,
        hasPreviewView: Boolean,
        jpegQuality: Int,
        bitrateBps: Int,
        prevUseCases: List<UseCase>,
        attachAnalyzer: (ImageAnalysis, Int, CameraFrameCallback?) -> Unit,
        onBeforeUnbind: () -> Unit,
    ): CameraXBoundState {
        bindHistory.add(spec.device.id)
        check(!failBeforeUnbind) { "build use-case failed" }
        if (prevUseCases.isNotEmpty()) onBeforeUnbind()
        if (failAfterUnbind) {
            failAfterUnbind = false
            error("rebind failed after unbind")
        }
        check(!failRestore) { "restore failed" }
        val preview = Preview.Builder().build()
        return CameraXBoundState(openCamera(spec), preview, null, null, null, listOf(preview))
    }

    override fun unbindUseCases(provider: ProcessCameraProvider?, useCases: List<UseCase>) {}
}
