package io.github.nativeview.camera.showcase

import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.Typeface
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.widget.CheckBox
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import androidx.activity.ComponentActivity
import io.github.nativeview.camera.ActivityCameraDelegate
import io.github.nativeview.camera.CameraPolicySupport
import io.github.nativeview.camera.NativeBarcodeDecoder
import io.github.nativeview.camera.NvCameraPreviewView
import io.github.nativeview.camera.generated.NvCameraTables
import io.github.nativeview.hybrid.CameraTorchMode
import io.github.nativeview.hybrid.CameraWhiteBalanceMode
import io.github.nativeview.hybrid.NvCameraPolicy
import io.github.nativeview.mediafit.generated.NvMediaFitValues
import io.github.nativeview.showcase.ShowcaseTheme
import io.github.nativeview.showcase.ShowcaseViews

/**
 * Standalone Android SDK Views showcase Activity driving live [io.github.nativeview.camera.AndroidCameraHost]
 * and single-source [NvCameraPolicy] / [NvCameraTables] / [NvMediaFitValues] contracts.
 */
class ShowcaseActivity : ComponentActivity() {
    lateinit var controller: ShowcaseController
        private set

    internal lateinit var cameraDelegate: ActivityCameraDelegate
        private set

    internal lateinit var previewSurfaceView: NvCameraPreviewView
        private set

    internal lateinit var palette: ShowcaseTheme
        private set

    private lateinit var ui: ShowcaseViews

    private lateinit var audioCheck: CheckBox
    private lateinit var qrCheck: CheckBox
    private lateinit var statusText: TextView
    private lateinit var previewText: TextView
    private lateinit var opticsText: TextView
    private lateinit var logText: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = ShowcaseViews(this)
        palette = ui.theme

        cameraDelegate = ActivityCameraDelegate(this)
        controller = ShowcaseController(context = applicationContext)
        controller.host.attachActivityDelegate(cameraDelegate)
        savedInstanceState?.let { state ->
            controller.restorePreviewSpec(
                fit = state.getInt(KEY_FIT, NvCameraTables.Values.CameraResizeMode.COVER),
                mirror = state.getInt(KEY_MIRROR, NvCameraTables.Values.CameraMirrorMode.AUTO),
                orientationLock = state.getInt(KEY_ORIENTATION, NvCameraTables.Values.CameraOrientationLock.AUTO),
                sampling = state.getInt(KEY_SAMPLING, NvMediaFitValues.ImageSampling.AUTO),
            )
            controller.includeAudio = state.getBoolean(KEY_INCLUDE_AUDIO, false)
            controller.barcodeScanEnabled = state.getBoolean(KEY_BARCODE_SCAN, false)
        }

        setContentView(buildUi())
        controller.onChanged = {
            runOnUiThread {
                if (!isDestroyed && !isFinishing) {
                    renderState()
                }
            }
        }
        renderState()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        val spec = controller.previewSpec
        outState.putInt(KEY_FIT, spec.fit)
        outState.putInt(KEY_MIRROR, spec.mirror)
        outState.putInt(KEY_ORIENTATION, spec.orientationLock)
        outState.putInt(KEY_SAMPLING, spec.sampling)
        outState.putBoolean(KEY_INCLUDE_AUDIO, controller.includeAudio)
        outState.putBoolean(KEY_BARCODE_SCAN, controller.barcodeScanEnabled)
    }

    override fun onDestroy() {
        if (::previewSurfaceView.isInitialized) {
            previewSurfaceView.unbind()
        }
        if (::controller.isInitialized) {
            controller.host.attachActivityDelegate(null)
            controller.dispose()
        }
        super.onDestroy()
    }

    private fun buildUi(): View {
        val scroll = ScrollView(this).apply {
            contentDescription = TAG_ROOT
            setBackgroundColor(palette.rootBg)
        }
        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val p = ui.dp(16)
            setPadding(p, p, p, p)
        }
        scroll.addView(
            column,
            ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
        )

        column.addView(
            TextView(this).apply {
                contentDescription = TAG_HEADING
                text = "NV Camera Showcase"
                textSize = 20f
                setTextColor(palette.primaryText)
                setTypeface(null, Typeface.BOLD)
            },
        )
        val minDiskMiB = NvCameraPolicy.CAMERA_MIN_START_DISK_BYTES / (1024L * 1024L)
        val stopDiskMiB = NvCameraPolicy.CAMERA_MIN_STOP_DISK_BYTES / (1024L * 1024L)
        column.addView(
            TextView(this).apply {
                text = "AndroidCameraHost · Policy: WB ${NvCameraPolicy.CAMERA_MIN_WB_TEMPERATURE_K}.." +
                    "${NvCameraPolicy.CAMERA_MAX_WB_TEMPERATURE_K}K ±${NvCameraPolicy.CAMERA_MAX_WB_TINT_ABS}, " +
                    "disk ${minDiskMiB}/${stopDiskMiB} MiB, ramp ${CameraPolicySupport.minZoomRampRate}.." +
                    "${CameraPolicySupport.maxZoomRampRate}x/s, snapQ=${NvCameraPolicy.CAMERA_DEFAULT_SNAPSHOT_QUALITY}"
                textSize = 12f
                setTextColor(palette.secondaryText)
                setPadding(0, ui.dp(4), 0, ui.dp(12))
            },
        )

        val hwCard = ui.card("Hardware, Permissions & Session")
        statusText = TextView(this).apply {
            contentDescription = TAG_STATUS
            textSize = 12f
            setTextColor(palette.primaryText)
            typeface = Typeface.MONOSPACE
        }
        hwCard.addView(statusText)
        audioCheck = CheckBox(this).apply {
            contentDescription = TAG_AUDIO_CHECK
            text = "Include Microphone Permission"
            setTextColor(palette.primaryText)
            buttonTintList = ColorStateList.valueOf(palette.primaryText)
            isChecked = controller.includeAudio
            setOnCheckedChangeListener { _, checked ->
                controller.includeAudio = checked
                renderState()
            }
        }
        hwCard.addView(audioCheck)
        qrCheck = CheckBox(this).apply {
            contentDescription = TAG_QR_CHECK
            text = "Scan QR Barcodes (Zero-Copy Direct)"
            setTextColor(palette.primaryText)
            buttonTintList = ColorStateList.valueOf(palette.primaryText)
            isChecked = controller.barcodeScanEnabled
            setOnCheckedChangeListener { _, checked ->
                controller.barcodeScanEnabled = checked
                renderState()
            }
        }
        hwCard.addView(qrCheck)
        hwCard.addView(
            ui.actionRow(
                listOf(
                    "Refresh Hardware" to { controller.refreshHardware() },
                    "Request Permission" to { controller.requestPermission() },
                    "Switch Device" to { controller.switchDevice() },
                ),
            ),
        )
        hwCard.addView(
            ui.actionRow(
                listOf(
                    "Open Session" to { controller.openSession() },
                    "Take Photo" to { controller.takePhoto() },
                    "Close Session" to { controller.closeSession() },
                ),
            ),
        )
        column.addView(hwCard)

        val previewCard = ui.card("Preview Presentation (NvCameraTables)")
        previewSurfaceView = NvCameraPreviewView(this).apply {
            contentDescription = TAG_PREVIEW_SURFACE
            setBackgroundColor(Color.BLACK)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ui.dp(200),
            ).apply {
                bottomMargin = ui.dp(8)
            }
        }
        previewCard.addView(previewSurfaceView)
        previewText = TextView(this).apply {
            contentDescription = TAG_PREVIEW
            textSize = 12f
            setTextColor(palette.primaryText)
            typeface = Typeface.MONOSPACE
            setPadding(0, 0, 0, ui.dp(6))
        }
        previewCard.addView(previewText)
        previewCard.addView(
            ui.actionRow(
                listOf(
                    "Fit Cover" to { controller.setFit(NvCameraTables.Values.CameraResizeMode.COVER) },
                    "Fit Contain" to { controller.setFit(NvCameraTables.Values.CameraResizeMode.CONTAIN) },
                    "Fit Fill" to { controller.setFit(NvCameraTables.Values.CameraResizeMode.FILL) },
                ),
            ),
        )
        previewCard.addView(
            ui.actionRow(
                listOf(
                    "Mirror Auto" to { controller.setMirror(NvCameraTables.Values.CameraMirrorMode.AUTO) },
                    "Mirror Never" to { controller.setMirror(NvCameraTables.Values.CameraMirrorMode.NEVER) },
                    "Mirror Always" to { controller.setMirror(NvCameraTables.Values.CameraMirrorMode.ALWAYS) },
                ),
            ),
        )
        previewCard.addView(
            ui.actionRow(
                listOf(
                    "Orient Auto" to { controller.setOrientationLock(NvCameraTables.Values.CameraOrientationLock.AUTO) },
                    "Orient Portrait" to { controller.setOrientationLock(NvCameraTables.Values.CameraOrientationLock.PORTRAIT) },
                    "Orient Land L" to { controller.setOrientationLock(NvCameraTables.Values.CameraOrientationLock.LANDSCAPE_LEFT) },
                ),
            ),
        )
        previewCard.addView(
            ui.actionRow(
                listOf(
                    "Sample Auto" to { controller.setSampling(NvMediaFitValues.ImageSampling.AUTO) },
                    "Sample Linear" to { controller.setSampling(NvMediaFitValues.ImageSampling.LINEAR) },
                    "Sample High" to { controller.setSampling(NvMediaFitValues.ImageSampling.HIGH) },
                ),
            ),
        )
        column.addView(previewCard)

        val opticsCard = ui.card("Optics, White Balance & 3A Policy Controls")
        opticsText = TextView(this).apply {
            contentDescription = TAG_OPTICS
            textSize = 12f
            setTextColor(palette.primaryText)
            typeface = Typeface.MONOSPACE
            setPadding(0, 0, 0, ui.dp(6))
        }
        opticsCard.addView(opticsText)
        opticsCard.addView(
            ui.actionRow(
                listOf(
                    "Zoom 1x" to { controller.setZoom(1.0f) },
                    "Zoom 2x" to { controller.setZoom(2.0f) },
                    "EV -1" to { controller.setExposureBias(-1.0f) },
                    "EV +1" to { controller.setExposureBias(1.0f) },
                ),
            ),
        )
        opticsCard.addView(
            ui.actionRow(
                listOf(
                    "Torch Off" to { controller.setTorch(CameraTorchMode.Off) },
                    "Torch On" to { controller.setTorch(CameraTorchMode.On) },
                    "Focus Center" to { controller.focusCenter() },
                ),
            ),
        )
        opticsCard.addView(
            ui.actionRow(
                listOf(
                    "WB Auto" to { controller.setWhiteBalance(CameraWhiteBalanceMode.Auto) },
                    "WB 5600K" to { controller.setWhiteBalance(CameraWhiteBalanceMode.Manual, 5600f, 0f) },
                    "WB Locked" to { controller.setWhiteBalance(CameraWhiteBalanceMode.Locked) },
                ),
            ),
        )
        opticsCard.addView(
            ui.actionRow(
                listOf(
                    "Lock 3A" to { controller.set3aLock(af = true, ae = true, awb = true) },
                    "Unlock 3A" to { controller.set3aLock(af = false, ae = false, awb = false) },
                ),
            ),
        )
        column.addView(opticsCard)

        val probeCard = ui.card("Policy Validation Probes")
        probeCard.addView(
            ui.actionRow(
                listOf(
                    "Run All ${ValidationProbe.entries.size} Probes" to { controller.runAllValidationProbes() },
                ),
            ),
        )
        for (chunk in ValidationProbe.entries.chunked(3)) {
            probeCard.addView(
                ui.actionRow(
                    chunk.map { probe ->
                        probe.label to { controller.runValidationProbe(probe) }
                    },
                ),
            )
        }
        column.addView(probeCard)

        val logCard = ui.card("Event & Operation Log")
        logCard.addView(ui.button("Clear Log") { controller.clearLog() })
        logText = TextView(this).apply {
            contentDescription = TAG_LOG
            textSize = 12f
            setTextColor(palette.primaryText)
            typeface = Typeface.MONOSPACE
            setPadding(0, ui.dp(6), 0, 0)
        }
        logCard.addView(logText)
        column.addView(logCard)

        return scroll
    }

    fun renderState() {
        val caps = controller.capabilities
        val dev = controller.selectedDevice
        statusText.text =
            "hasCamera=${caps.hasCamera}  photo=${caps.supportsPhoto}  video=${caps.supportsVideoRecording}  " +
                "torch=${caps.supportsTorch}  hdr=${caps.supportsHdr}  raw=${caps.supportsRaw}\n" +
                "permission=${controller.permissionState.name}  devices=${controller.devices.size}  " +
                "formats=${controller.formats.size}  session=#${controller.sessionId} (${controller.sessionState.name})\n" +
                "selected=${dev?.name ?: "(none)"}\n" +
                "qrScan=${controller.barcodeScanEnabled}  native=${NativeBarcodeDecoder.isNativeAvailable}  " +
                "directCalls=${NativeBarcodeDecoder.directDecodeCount}  fallbackCopies=${NativeBarcodeDecoder.fallbackCopyCount}" +
                (controller.lastBarcode?.let { "\nlastQr=$it" } ?: "") +
                "\nlastOp=${controller.lastOperation}" +
                (controller.lastError?.let { "\nerror=$it" } ?: "")

        val spec = controller.previewSpec
        previewSurfaceView.bind(controller.host, spec)
        previewText.text =
            "sessionId=${spec.sessionId}  fit=${ShowcaseProbes.fitLabel(spec.fit)} (${spec.toPreviewViewScaleType().name})\n" +
                "mirror=${ShowcaseProbes.mirrorLabel(spec.mirror)}  " +
                "orient=${ShowcaseProbes.orientationLabel(spec.orientationLock)}  " +
                "sampling=${ShowcaseProbes.samplingLabel(spec.sampling)}"

        opticsText.text =
            "zoom=${"%.1f".format(controller.zoom)}x  ev=${"%+.1f".format(controller.exposureBias)}  " +
                "torch=${controller.torchMode.name}  wb=${controller.wbMode.name}(${controller.wbTempK.toInt()}K)\n" +
                "3A lock: AF=${controller.lockAf} AE=${controller.lockAe} AWB=${controller.lockAwb}"

        logText.text = controller.events.joinToString("\n") { ev ->
            "#${ev.sequence} [${ev.action}] ${ev.status}: ${ev.detail}"
        }.ifEmpty { "(no events)" }
    }

    companion object {
        const val TAG_ROOT = "camera_root"
        const val TAG_HEADING = "camera_heading"
        const val TAG_STATUS = "camera_status"
        const val TAG_PREVIEW = "camera_preview"
        const val TAG_PREVIEW_SURFACE = "camera_preview_surface"
        const val TAG_OPTICS = "camera_optics"
        const val TAG_AUDIO_CHECK = "camera_audio_check"
        const val TAG_QR_CHECK = "camera_qr_check"
        const val TAG_LOG = "camera_log"

        private const val KEY_FIT = "nv.camera.fit"
        private const val KEY_MIRROR = "nv.camera.mirror"
        private const val KEY_ORIENTATION = "nv.camera.orientation"
        private const val KEY_SAMPLING = "nv.camera.sampling"
        private const val KEY_INCLUDE_AUDIO = "nv.camera.include_audio"
        private const val KEY_BARCODE_SCAN = "nv.camera.barcode_scan"
    }
}
