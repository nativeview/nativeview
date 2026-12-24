package io.github.nativeview.android.jni

import io.github.nativeview.host.BinReader
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.RuntimeSurface
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.WireCodec
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.hybrid.AppPresence
import io.github.nativeview.hybrid.AppSceneCapabilities
import io.github.nativeview.hybrid.AppSceneHostBridge
import io.github.nativeview.hybrid.CameraCapabilities
import io.github.nativeview.hybrid.CameraDeviceInfo
import io.github.nativeview.hybrid.CameraFormatInfo
import io.github.nativeview.hybrid.CameraHostBridge
import io.github.nativeview.hybrid.CameraLensKind
import io.github.nativeview.hybrid.CameraPermissionState
import io.github.nativeview.hybrid.CameraPixelFormatKind
import io.github.nativeview.hybrid.CameraPosition
import io.github.nativeview.hybrid.CameraReactionKind
import io.github.nativeview.hybrid.CameraStabilizationMode
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CameraSessionState
import io.github.nativeview.hybrid.CameraTorchMode
import io.github.nativeview.hybrid.CameraVideoEffectKind
import io.github.nativeview.hybrid.CameraVideoEffectsState
import io.github.nativeview.hybrid.CameraWhiteBalanceMode
import io.github.nativeview.hybrid.CapturedPhoto
import io.github.nativeview.hybrid.ClipboardClient
import io.github.nativeview.hybrid.ClipboardHostBridge
import io.github.nativeview.hybrid.DisplayInfo
import io.github.nativeview.hybrid.FilePickerOptions
import io.github.nativeview.hybrid.FilesystemHostBridge
import io.github.nativeview.hybrid.FlyoutReanchorSpec
import io.github.nativeview.hybrid.HapticStyle
import io.github.nativeview.hybrid.HapticsHostBridge
import io.github.nativeview.hybrid.AppSceneProvider
import io.github.nativeview.hybrid.CameraProvider
import io.github.nativeview.hybrid.ClipboardFormat
import io.github.nativeview.hybrid.ClipboardProvider
import io.github.nativeview.hybrid.RichClipboardPayload
import io.github.nativeview.hybrid.FilesystemProvider
import io.github.nativeview.hybrid.HapticsProvider
import io.github.nativeview.hybrid.SecureStoreProvider
import io.github.nativeview.hybrid.SystemEnvProvider
import io.github.nativeview.hybrid.ImpactStyle
import io.github.nativeview.hybrid.InteractionHaptic
import io.github.nativeview.hybrid.LocaleSnapshot
import io.github.nativeview.hybrid.NotificationHaptic
import io.github.nativeview.hybrid.PhotoCaptureOptions
import io.github.nativeview.hybrid.RawColorScheme
import io.github.nativeview.hybrid.RawContrastLevel
import io.github.nativeview.hybrid.RawThemeSnapshot
import io.github.nativeview.hybrid.RecordedVideo
import io.github.nativeview.hybrid.RecordingOptions
import io.github.nativeview.hybrid.SaveFileOptions
import io.github.nativeview.hybrid.SceneState
import io.github.nativeview.hybrid.ScreenRect
import io.github.nativeview.hybrid.SecureStoreHostBridge
import io.github.nativeview.hybrid.SnapshotOptions
import io.github.nativeview.hybrid.StandardPathKind
import io.github.nativeview.hybrid.SurfaceLifecycleKind
import io.github.nativeview.hybrid.SurfaceOpenSpec
import io.github.nativeview.hybrid.SystemEnvClient
import io.github.nativeview.hybrid.SystemEnvHostBridge
import io.github.nativeview.hybrid.TextDirection
import io.github.nativeview.linking.LinkingNative
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference

private fun require(cond: Boolean, msg: String) {
    if (!cond) throw AssertionError("DirectFfiJniTest FAILED: $msg")
}

fun main(args: Array<String>) {
    require(args.isNotEmpty(), "expected path to nv_mock_direct_ffi module")
    val appSoPath = args[0]
    System.loadLibrary("nv_android_shell")

    val regFn = NativeRuntime.registerHostOpsPtr()
    val unregFn = NativeRuntime.unregisterHostOpsPtr()
    val wireFn = NativeRuntime.registerWireBridgePtr()
    val eventFn = NativeRuntime.directEventEmitPtr()
    require(regFn != 0L, "registerHostOpsPtr must be non-zero")
    require(unregFn != 0L, "unregisterHostOpsPtr must be non-zero")
    require(wireFn != 0L, "registerWireBridgePtr must be non-zero")
    require(eventFn != 0L, "directEventEmitPtr must be non-zero")

    val cancelledRequests = AtomicInteger(0)
    val hapticsCalls = AtomicInteger(0)

    val clipImpl = object : ClipboardProvider {
        private var current: String? = null
        private var currentPng: ByteArray? = null
        private var currentFiles: List<String>? = null
        override fun readText(surfaceToken: Long): String? = current
        override fun writeText(surfaceToken: Long, text: String) { current = text }
        override fun hasText(surfaceToken: Long): Boolean = current != null
        override fun clear(surfaceToken: Long) { current = null; currentPng = null; currentFiles = null }
        override fun readTextAsync(surfaceToken: Long, requestId: Long, onDone: (Int, String?) -> Unit) {
            onDone(WireCodec.ModStatus.OK.code, current)
        }
        override fun writeTextAsync(surfaceToken: Long, requestId: Long, text: String, onDone: (Int) -> Unit) {
            current = text
            onDone(WireCodec.ModStatus.OK.code)
        }
        override fun readRich(surfaceToken: Long): RichClipboardPayload? =
            current?.let { RichClipboardPayload(plainText = it) }
        override fun writeRich(surfaceToken: Long, payload: RichClipboardPayload) {
            current = payload.plainText ?: payload.html ?: payload.rtf
        }
        override fun hasFormat(surfaceToken: Long, format: ClipboardFormat): Boolean = when (format) {
            ClipboardFormat.PlainText -> !current.isNullOrEmpty()
            ClipboardFormat.ImagePng -> currentPng != null
            ClipboardFormat.FileList -> !currentFiles.isNullOrEmpty()
            else -> false
        }
        override fun readRichAsync(surfaceToken: Long, requestId: Long, onDone: (Int, RichClipboardPayload?) -> Unit) {
            onDone(WireCodec.ModStatus.OK.code, readRich(surfaceToken))
        }
        override fun writeRichAsync(surfaceToken: Long, requestId: Long, payload: RichClipboardPayload, onDone: (Int) -> Unit) {
            writeRich(surfaceToken, payload)
            onDone(WireCodec.ModStatus.OK.code)
        }
        override fun readImagePng(surfaceToken: Long): ByteArray? = currentPng?.copyOf()
        override fun writeImagePng(surfaceToken: Long, png: ByteArray) { currentPng = png.copyOf() }
        override fun readImagePngAsync(surfaceToken: Long, requestId: Long, onDone: (Int, ByteArray?) -> Unit) {
            onDone(WireCodec.ModStatus.OK.code, currentPng?.copyOf())
        }
        override fun writeImagePngAsync(surfaceToken: Long, requestId: Long, png: ByteArray, onDone: (Int) -> Unit) {
            currentPng = png.copyOf()
            onDone(WireCodec.ModStatus.OK.code)
        }
        override fun readFiles(surfaceToken: Long): List<String>? = currentFiles?.toList()
        override fun writeFiles(surfaceToken: Long, paths: List<String>) { currentFiles = paths.toList() }
        override fun readFilesAsync(surfaceToken: Long, requestId: Long, onDone: (Int, List<String>?) -> Unit) {
            onDone(WireCodec.ModStatus.OK.code, currentFiles?.toList())
        }
        override fun writeFilesAsync(surfaceToken: Long, requestId: Long, paths: List<String>, onDone: (Int) -> Unit) {
            currentFiles = paths.toList()
            onDone(WireCodec.ModStatus.OK.code)
        }
        override fun cancel(surfaceToken: Long, requestId: Long) {
            cancelledRequests.incrementAndGet()
        }
    }

    val fsImpl = object : FilesystemProvider {
        override fun capabilities(surfaceToken: Long): io.github.nativeview.hybrid.FilesystemCapabilities =
            io.github.nativeview.hybrid.FilesystemCapabilities(
                supportsAppStorage = true,
                supportsUserDirs = true,
                supportsPickFiles = true,
                supportsPickDirectories = true,
                supportsSaveInPlace = true,
                supportsFileIo = true,
                supportsPersistableGrants = true,
                supportsRawPaths = true,
            )
        override fun standardPath(surfaceToken: Long, kind: StandardPathKind): String = "/nv/mock/${kind.name.lowercase()}"
        override fun pickFiles(surfaceToken: Long, requestId: Long, opts: FilePickerOptions, onDone: (Int, List<String>?) -> Unit) {
            when (opts.title) {
                "dismiss" -> onDone(WireCodec.ModStatus.OK.code, emptyList())
                "null_bug" -> onDone(WireCodec.ModStatus.OK.code, null)
                else -> {
                    // Deliberately left pending until hot-reload triggers cancel().
                }
            }
        }
        override fun saveFile(surfaceToken: Long, requestId: Long, opts: SaveFileOptions, onDone: (Int, String?) -> Unit) {
            onDone(WireCodec.ModStatus.OK.code, "/nv/mock/saved.txt")
        }
        override fun readFile(surfaceToken: Long, requestId: Long, uri: String, onDone: (Int, ByteArray?) -> Unit) {
            onDone(WireCodec.ModStatus.OK.code, byteArrayOf(1, 2, 3))
        }
        override fun writeFile(surfaceToken: Long, requestId: Long, uri: String, data: ByteArray, onDone: (Int) -> Unit) {
            onDone(WireCodec.ModStatus.OK.code)
        }
        override fun deleteFile(surfaceToken: Long, requestId: Long, uri: String, onDone: (Int) -> Unit) {
            onDone(WireCodec.ModStatus.OK.code)
        }
        override fun persistGrant(surfaceToken: Long, requestId: Long, uri: String, mode: io.github.nativeview.hybrid.AccessMode, onDone: (Int, String?) -> Unit) {
            onDone(WireCodec.ModStatus.OK.code, uri)
        }
        override fun resolveGrant(surfaceToken: Long, requestId: Long, token: String, onDone: (Int, String?) -> Unit) {
            onDone(WireCodec.ModStatus.OK.code, token)
        }
        override fun checkGrant(surfaceToken: Long, requestId: Long, uri: String, mode: io.github.nativeview.hybrid.AccessMode, onDone: (Int, io.github.nativeview.hybrid.GrantState?) -> Unit) {
            onDone(WireCodec.ModStatus.OK.code, io.github.nativeview.hybrid.GrantState.Granted)
        }
        override fun requestGrant(surfaceToken: Long, requestId: Long, uri: String, mode: io.github.nativeview.hybrid.AccessMode, onDone: (Int, io.github.nativeview.hybrid.GrantState?) -> Unit) {
            onDone(WireCodec.ModStatus.OK.code, io.github.nativeview.hybrid.GrantState.Granted)
        }
        override fun releaseGrant(surfaceToken: Long, requestId: Long, token: String, onDone: (Int) -> Unit) {
            onDone(WireCodec.ModStatus.OK.code)
        }
        override fun cancel(surfaceToken: Long, requestId: Long) {
            cancelledRequests.incrementAndGet()
        }
    }

    val secImpl = object : SecureStoreProvider {
        private val map = HashMap<String, ByteArray>()
        private fun key(s: String, a: String): String {
            if (s.isEmpty() || a.isEmpty()) {
                throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "empty key")
            }
            return "$s\u0000$a"
        }
        override fun get(surfaceToken: Long, service: String, account: String): ByteArray? = map[key(service, account)]
        override fun set(surfaceToken: Long, service: String, account: String, secret: ByteArray) {
            map[key(service, account)] = secret.copyOf()
        }
        override fun delete(surfaceToken: Long, service: String, account: String): Boolean = map.remove(key(service, account)) != null
    }

    // The real Android Linking leaf (`LinkingNative` + C++ `Core.cpp`) with a JVM
    // opener standing in for `Intent.ACTION_VIEW` (contract validation happens in C++ first).
    val opened = ArrayList<String>()
    val lnkOpener = object : LinkingNative.Opener {
        override fun open(url: String): Int {
            opened.add(url)
            return WireCodec.ModStatus.OK.code
        }
        override fun canOpen(url: String): Int = if (url.startsWith("https://")) 1 else 0
    }

    val sysImpl = object : SystemEnvProvider {
        override fun getTheme(surfaceToken: Long): RawThemeSnapshot = RawThemeSnapshot(
            colorScheme = RawColorScheme.Dark,
            contrast = RawContrastLevel.High,
            reducedMotion = true,
            reducedTransparency = false,
            accentRgba = 0xAABBCCFF.toInt(),
            fontScaleX1000 = 1250,
            scaleFactorX100 = 300,
        )
        override fun getLocale(surfaceToken: Long): LocaleSnapshot = LocaleSnapshot(
            tag = "en-US",
            language = "en",
            region = "US",
            textDirection = TextDirection.Ltr,
            uses24hClock = true,
            timezone = "UTC",
        )
    }

    val hapImpl = object : HapticsProvider {
        override fun impact(surfaceToken: Long, style: ImpactStyle) { hapticsCalls.incrementAndGet() }
        override fun notification(surfaceToken: Long, kind: NotificationHaptic) { hapticsCalls.incrementAndGet() }
        override fun selection(surfaceToken: Long) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "selection unsupported")
        }
        override fun interaction(surfaceToken: Long, kind: InteractionHaptic) { hapticsCalls.incrementAndGet() }
        override fun prepare(surfaceToken: Long, style: HapticStyle) { hapticsCalls.incrementAndGet() }
    }

    val appSceneImpl = object : AppSceneProvider {
        override fun capabilities(surfaceToken: Long): AppSceneCapabilities = AppSceneCapabilities(
            supportsMultiSurface = true,
            supportsAccessoryMode = false,
            supportsAnchoredFlyout = true,
            supportsStatusItemAnchor = false,
            supportsGlobalPositioning = false,
            supportsSheet = true,
            supportsPip = true,
            supportsBackdropMaterial = false,
            supportsAppBadge = true,
        )
        override fun setAppPresence(surfaceToken: Long, presence: AppPresence) {}
        override fun setAppBadge(surfaceToken: Long, label: String?) {}
        override fun requestAppQuit(surfaceToken: Long) {}
        override fun openSurface(surfaceToken: Long, spec: SurfaceOpenSpec): Int = 1
        override fun toggleSurface(surfaceToken: Long, spec: SurfaceOpenSpec): Int? = 1
        override fun closeSurface(surfaceToken: Long, surfaceId: Int, force: Boolean) {}
        override fun focusSurface(surfaceToken: Long, surfaceId: Int) {}
        override fun setSurfaceTitle(surfaceToken: Long, surfaceId: Int, title: String) {}
        override fun setSurfaceBounds(surfaceToken: Long, surfaceId: Int, bounds: ScreenRect) {}
        override fun setSurfaceState(surfaceToken: Long, surfaceId: Int, state: SceneState) {}
        override fun reanchorFlyout(surfaceToken: Long, spec: FlyoutReanchorSpec) {}
        override fun respondCloseRequest(surfaceToken: Long, surfaceId: Int, allow: Boolean) {}
        override fun listDisplays(surfaceToken: Long): List<DisplayInfo> = emptyList()
    }

    val cameraTeardowns = AtomicInteger(0)
    val cameraCancels = AtomicInteger(0)
    val cameraImpl = object : CameraProvider {
        override fun capabilities(surfaceToken: Long): CameraCapabilities = CameraCapabilities(
            hasCamera = true,
            supportsPhoto = true,
            supportsVideoRecording = true,
            supportsTorch = true,
            supportsMultiCam = true,
            supportsHdr = true,
            supportsRaw = true,
            maxConcurrentSessions = 2,
        )
        override fun checkPermission(surfaceToken: Long, includeAudio: Boolean): CameraPermissionState = CameraPermissionState.Granted
        override fun requestPermission(surfaceToken: Long, requestId: Long, includeAudio: Boolean, onDone: (Int, CameraPermissionState?) -> Unit) {
            onDone(WireCodec.ModStatus.OK.code, CameraPermissionState.Granted)
        }
        override fun listDevices(surfaceToken: Long): List<CameraDeviceInfo> = listOf(
            CameraDeviceInfo(
                id = "jni-back",
                name = "JNI Back",
                position = CameraPosition.Back,
                lensKind = CameraLensKind.DualWide,
                hasFlash = true,
                hasTorch = true,
                isMultiCam = true,
                minZoom = 0.5f,
                maxZoom = 10.0f,
                neutralZoom = 1.0f,
                minExposureBias = -4.0f,
                maxExposureBias = 4.0f,
                sensorOrientationDeg = 90,
                minIso = 50.0f,
                maxIso = 3200.0f,
                minExposureDurationNs = 100_000L,
                maxExposureDurationNs = 1_000_000_000L,
                supportsManual3a = true,
                supportsWbGains = true,
                supportsRaw = true,
                virtualSwitchOverZoomFactors = listOf(2.0f, 5.0f),
            )
        )
        override fun listFormats(surfaceToken: Long, deviceId: String): List<CameraFormatInfo> = listOf(
            CameraFormatInfo(
                formatId = 1,
                photoWidth = 4032,
                photoHeight = 3024,
                videoWidth = 1920,
                videoHeight = 1080,
                minFps = 24f,
                maxFps = 60f,
                supportsVideoHdr = true,
                supportsPhotoHdr = true,
                supportsLowLightBoost = false,
                pixelFormat = CameraPixelFormatKind.P010,
                supportedStabilization = listOf(CameraStabilizationMode.Standard),
            )
        )
        override fun openSession(surfaceToken: Long, requestId: Long, config: CameraSessionConfig, onDone: (Int, Int?) -> Unit) {
            onDone(WireCodec.ModStatus.OK.code, 1)
        }
        override fun configureSession(surfaceToken: Long, requestId: Long, sessionId: Int, config: CameraSessionConfig, onDone: (Int) -> Unit) {
            onDone(WireCodec.ModStatus.OK.code)
        }
        override fun setActive(surfaceToken: Long, sessionId: Int, active: Boolean) {}
        override fun closeSession(surfaceToken: Long, sessionId: Int) {}
        override fun setZoom(surfaceToken: Long, sessionId: Int, zoom: Float) {}
        override fun setTorch(surfaceToken: Long, sessionId: Int, mode: CameraTorchMode) {
            if (sessionId == 99) throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "session not found")
        }
        override fun focusPoint(surfaceToken: Long, sessionId: Int, x: Float, y: Float) {}
        override fun setExposureBias(surfaceToken: Long, sessionId: Int, ev: Float) {}
        override fun rampZoom(surfaceToken: Long, sessionId: Int, zoom: Float, rate: Float) {}
        override fun cancelZoomRamp(surfaceToken: Long, sessionId: Int) {}
        override fun setManualExposure(surfaceToken: Long, sessionId: Int, iso: Float, durationNs: Long) {}
        override fun setWhiteBalance(surfaceToken: Long, sessionId: Int, mode: CameraWhiteBalanceMode, temperatureK: Float, tint: Float) {}
        override fun set3aLock(surfaceToken: Long, sessionId: Int, lockAf: Boolean, lockAe: Boolean, lockAwb: Boolean) {}
        override fun takePhoto(surfaceToken: Long, requestId: Long, sessionId: Int, opts: PhotoCaptureOptions, onDone: (Int, CapturedPhoto?) -> Unit) {
            onDone(
                WireCodec.ModStatus.OK.code,
                CapturedPhoto(
                    filePath = "/tmp/jni_photo.jpg",
                    width = 4032,
                    height = 3024,
                    orientationDeg = 90,
                    isMirrored = false,
                    timestampNs = 12345L,
                    rawFilePath = null,
                    iso = 200f,
                    exposureDurationNs = 8_000_000L,
                    apertureFNumber = 1.8f,
                    focalLengthMm = 26f,
                ),
            )
        }
        override fun takeSnapshot(surfaceToken: Long, requestId: Long, sessionId: Int, opts: SnapshotOptions, onDone: (Int, CapturedPhoto?) -> Unit) {
            onDone(
                WireCodec.ModStatus.OK.code,
                CapturedPhoto(
                    filePath = opts.outputPath ?: "/tmp/jni_snapshot.jpg",
                    width = 1920,
                    height = 1080,
                    orientationDeg = 0,
                    isMirrored = false,
                    timestampNs = 12346L,
                    rawFilePath = null,
                    iso = 0f,
                    exposureDurationNs = 0L,
                    apertureFNumber = 0f,
                    focalLengthMm = 0f,
                ),
            )
        }
        override fun startRecording(surfaceToken: Long, requestId: Long, sessionId: Int, opts: RecordingOptions, onDone: (Int) -> Unit) {
            onDone(WireCodec.ModStatus.OK.code)
        }
        override fun pauseRecording(surfaceToken: Long, sessionId: Int) {}
        override fun resumeRecording(surfaceToken: Long, sessionId: Int) {}
        override fun stopRecording(surfaceToken: Long, requestId: Long, sessionId: Int, onDone: (Int, RecordedVideo?) -> Unit) {
            onDone(
                WireCodec.ModStatus.OK.code,
                RecordedVideo(
                    filePath = "/tmp/jni_rec.mp4",
                    durationMs = 1500L,
                    bytesWritten = 65536L,
                    width = 1920,
                    height = 1080,
                    hasAudio = false,
                ),
            )
        }
        override fun getVideoEffects(surfaceToken: Long, sessionId: Int): CameraVideoEffectsState = CameraVideoEffectsState()
        override fun setVideoEffectEnabled(surfaceToken: Long, sessionId: Int, effect: CameraVideoEffectKind, enabled: Boolean) {}
        override fun setVideoEffectIntensity(surfaceToken: Long, sessionId: Int, effect: CameraVideoEffectKind, value: Float) {}
        override fun setBackgroundReplacementUrl(surfaceToken: Long, sessionId: Int, url: String) {}
        override fun performReaction(surfaceToken: Long, sessionId: Int, reaction: CameraReactionKind) {}
        override fun showSystemVideoEffectsUi(surfaceToken: Long) {}
        override fun cancel(surfaceToken: Long, requestId: Long) {
            cameraCancels.incrementAndGet()
        }
        override fun onSurfaceTeardown(surfaceToken: Long) {
            cameraTeardowns.incrementAndGet()
        }
    }

    val appSceneReg = AppSceneHostBridge.register(regFn, appSceneImpl, unregFn, wireFn)
    val cameraReg = CameraHostBridge.register(regFn, cameraImpl, unregFn, wireFn)
    val clipReg = ClipboardHostBridge.register(regFn, clipImpl, unregFn, wireFn)
    val fsReg = FilesystemHostBridge.register(regFn, fsImpl, unregFn, wireFn)
    val secReg = SecureStoreHostBridge.register(regFn, secImpl, unregFn, wireFn)
    require(LinkingNative.acquire(lnkOpener) == 0, "LinkingNative.acquire failed")
    require(LinkingNative.deliverLaunch(11, "nv://launch/home") == 0, "deliverLaunch failed")
    require(LinkingNative.deliver(11, "not a url") == WireCodec.ModStatus.INVALID_ARG.code, "invalid URL must be rejected")
    val sysReg = SystemEnvHostBridge.register(regFn, sysImpl, unregFn, wireFn)
    val hapReg = HapticsHostBridge.register(regFn, hapImpl, unregFn, wireFn)

    try {
        var lastLabel = ""
        var exerciseSeen = false
        var exerciseOk = false
        var exerciseDetail = ""

        RuntimeSurface(11, 400f, 800f, 2f) { it.run() }.use { surface ->
            surface.setFrameConsumer { scene: SceneReader, _ ->
                val textTable = scene.findTable(NvTables.Text.KEY)
                if (textTable != null) {
                    val row = scene.rowOf(textTable, 2)
                    if (row >= 0) {
                        lastLabel = scene.text(textTable, row, NvTables.Text.TEXT)
                    }
                }
            }
            surface.setEmittedEventConsumer { batch ->
                val reader = EventRingReader().attach(batch)
                for (i in 0 until reader.count()) {
                    if (reader.customName(i) == "onExerciseAll") {
                        exerciseSeen = true
                        val br = BinReader(reader.customData(i))
                        val map = br.beginMap()
                        repeat(map.count) {
                            when (br.readMapKey()) {
                                "ok" -> exerciseOk = br.readBool()
                                "detail" -> exerciseDetail = br.readStr()
                                else -> br.skipValue()
                            }
                        }
                        br.end(map)
                    }
                }
            }

            require(surface.attachApp(appSoPath, false) == NvRuntimeAbi.STATUS_OK, "attachApp failed: ${surface.lastError()}")
            require(surface.hostIngress().directSurfaceTokenPacked() != 0L, "directSurfaceTokenPacked must be non-zero after attach")
            surface.render()
            require(lastLabel.contains("launch_n=1 launch=nv://launch/home "), "cold-start URL not drained on bind: $lastLabel")

            // 1. Exercise all 6 Kotlin Hybrid*Host bridges over JNI (>20 KiB clipboard, >18 KiB secure-store, error codes, async read).
            require(surface.send { it.custom(1, 1L, "exercise_all", null) } == NvRuntimeAbi.STATUS_OK, "send exercise_all failed")
            surface.render()
            require(exerciseSeen, "onExerciseAll emitted event not observed")
            require(exerciseOk, "exercise_all failed: $exerciseDetail")
            require(hapticsCalls.get() == 2, "expected 2 haptics calls, got ${hapticsCalls.get()}")
            require(lastLabel.contains("async=1"), "expected async=1 in label, got: $lastLabel")
            require(lastLabel.contains("async_len=20494"), "expected full 20494-byte async clipboard payload, got: $lastLabel")

            // 1b. Verify non-optional `pick_files` dismissal (OK + empty Vec) vs invalid null guard (CODEC).
            require(surface.send { it.custom(1, 10L, "test_pick_dismiss", null) } == NvRuntimeAbi.STATUS_OK, "send test_pick_dismiss failed")
            require(surface.send { it.custom(1, 11L, "test_pick_null_guard", null) } == NvRuntimeAbi.STATUS_OK, "send test_pick_null_guard failed")
            surface.render()
            require(lastLabel.contains("pick_dismiss=1"), "pick_files dismissal did not deliver OK empty Vec: $lastLabel")
            require(lastLabel.contains("pick_null_codec=1"), "pick_files null guard did not deliver CODEC: $lastLabel")

            // 2. Deliver a deep link (queue, then payload-free `url_received`) and push retained
            //    `theme_changed` + `locale_changed` via generated bridges.
            val deliverRc = LinkingNative.deliver(11, "nv://android/route?a=1")
            require(deliverRc >= 0, "LinkingNative.deliver failed: $deliverRc")
            val retainedTheme = RawThemeSnapshot(
                colorScheme = RawColorScheme.Dark,
                contrast = RawContrastLevel.High,
                reducedMotion = true,
                reducedTransparency = false,
                accentRgba = 0x112233FF,
                fontScaleX1000 = 1100,
                scaleFactorX100 = 275,
            )
            val emitThemeRc = SystemEnvHostBridge.emitThemeChanged(eventFn, 0L, 0L, retainedTheme)
            require(emitThemeRc >= 0, "emitThemeChanged failed: $emitThemeRc")
            val emitLocRc = SystemEnvHostBridge.emitLocaleChanged(eventFn, 0L, 0L, sysImpl.getLocale(0L))
            require(emitLocRc >= 0, "emitLocaleChanged failed: $emitLocRc")
            val emitSceneRc = AppSceneHostBridge.emitSurfaceLifecycle(eventFn, 0L, 0L, 1, SurfaceLifecycleKind.Opened)
            require(emitSceneRc >= 0, "emitSurfaceLifecycle failed: $emitSceneRc")
            val emitPresRc = AppSceneHostBridge.emitPresenceChanged(eventFn, 0L, 0L, AppPresence.Standard)
            require(emitPresRc >= 0, "emitPresenceChanged failed: $emitPresRc")
            val emitCamRc = CameraHostBridge.emitSessionStateChanged(eventFn, 0L, 0L, 1, CameraSessionState.Active)
            require(emitCamRc >= 0, "emitSessionStateChanged failed: $emitCamRc")
            surface.render()
            require(lastLabel.contains("url_ev=1") && lastLabel.contains("url=nv://android/route?a=1"), "url event missing: $lastLabel")
            require(lastLabel.contains("scheme=2") && lastLabel.contains("accent=112233FF"), "theme event missing: $lastLabel")
            require(lastLabel.contains("locale_ev=1"), "locale event missing: $lastLabel")

            // 3. Start a pending async filesystem request + mark state, then execute Tier-2 hot reload:
            //    proves BOTH async cancel propagation AND retained theme_changed replay across reload!
            require(surface.send { it.custom(1, 2L, "mark_state", null) } == NvRuntimeAbi.STATUS_OK, "send mark_state failed")
            require(surface.send { it.custom(1, 3L, "start_pending_pick", null) } == NvRuntimeAbi.STATUS_OK, "send start_pending_pick failed")
            surface.render()
            require(cancelledRequests.get() == 0, "cancel fired prematurely")

            require(surface.attachApp(appSoPath, true) == NvRuntimeAbi.STATUS_OK, "hot reload attachApp failed: ${surface.lastError()}")
            surface.render()
            require(cancelledRequests.get() == 1, "expected 1 cancelled async request on hot reload, got ${cancelledRequests.get()}")
            require(lastLabel.contains("state=reloaded_ok"), "state not carried across reload: $lastLabel")
            require(lastLabel.contains("scheme=2") && lastLabel.contains("accent=112233FF"), "retained theme_changed not replayed after reload: $lastLabel")

            // Stress 128 JNI deliveries under `-Xcheck:jni` (0 local-ref leaks); the 16-entry
            // queue keeps the newest and one drain routes the tail.
            for (iter in 0 until 128) {
                require(LinkingNative.deliver(11, "nv://stress/$iter") >= 0, "stress deliver failed at $iter")
            }
            surface.render()
            require(lastLabel.contains("url=nv://stress/127"), "stress tail missing: $lastLabel")

            // 4. Live `JniNvTransport` + `SystemEnvClient`: sync invoke through DirectWireBridge,
            //    retained replay for multi-subscribers, re-entrant unsubscribe (no deadlock), and
            //    4-thread concurrent subscribe/unsubscribe + emit stress under `-Xcheck:jni`.
            JniNvTransport(surface.handle()).use { jniTx ->
                val sysClient = SystemEnvClient(jniTx)
                require(sysClient.getTheme().accentRgba == 0xAABBCCFF.toInt(), "JniNvTransport getTheme failed")
                require(sysClient.getLocale().tag == "en-US", "JniNvTransport getLocale failed")

                runBlocking {
                    val seenA = AtomicInteger(0)
                    val seenB = AtomicInteger(0)
                    val jobA = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                        sysClient.themeChanged.collect { seenA.incrementAndGet() }
                    }
                    val jobB = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                        sysClient.themeChanged.collect { seenB.incrementAndGet() }
                    }
                    require(seenA.get() >= 1 && seenB.get() >= 1, "JniNvTransport retained replay missing: A=${seenA.get()} B=${seenB.get()}")
                    require(SystemEnvHostBridge.emitThemeChanged(eventFn, 0L, 0L, retainedTheme) >= 0, "live emit failed")
                    jobA.cancel()
                    jobA.join()
                    val aAfter = seenA.get()
                    require(SystemEnvHostBridge.emitThemeChanged(eventFn, 0L, 0L, retainedTheme) >= 0, "live emit 2 failed")
                    require(seenA.get() == aAfter && seenB.get() > aAfter, "JniNvTransport unsubscribe isolation failed")
                    jobB.cancel()
                    jobB.join()

                    // Re-entrant unsubscribe during retained replay must not deadlock.
                    val selfHits = AtomicInteger(0)
                    val selfRef = AtomicReference<Job?>(null)
                    val selfJob = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                        sysClient.themeChanged.collect {
                            selfHits.incrementAndGet()
                            selfRef.get()?.cancel()
                        }
                    }
                    selfRef.set(selfJob)
                    selfJob.cancel()
                    selfJob.join()
                    require(selfHits.get() >= 1, "re-entrant JNI retained replay did not fire")
                }

                // Multi-threaded subscribe/unsubscribe + emit race stress under `-Xcheck:jni`.
                val stopStress = AtomicBoolean(false)
                val stressHits = AtomicInteger(0)
                val workers = List(4) {
                    Thread {
                        runBlocking {
                            repeat(60) {
                                val j = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                                    sysClient.themeChanged.collect { stressHits.incrementAndGet() }
                                }
                                Thread.yield()
                                j.cancel()
                                j.join()
                            }
                        }
                    }.apply { start() }
                }
                val emitter = Thread {
                    while (!stopStress.get()) {
                        SystemEnvHostBridge.emitThemeChanged(eventFn, 0L, 0L, retainedTheme)
                    }
                }.apply { start() }
                workers.forEach { it.join() }
                stopStress.set(true)
                emitter.join()
                require(stressHits.get() > 0, "JNI event stress delivered zero events")

                // 5. Live `ClipboardClient(jniTx)` cross-language call through `JniNvTransport` ->
                //    `libnv_runtime` -> `DirectWireBridge` -> `ClipboardHostBridge`!
                val clipClient = ClipboardClient(jniTx)
                clipClient.writeText("jni-live-clipboard-🚀")
                require(clipClient.hasText(), "JniNvTransport ClipboardClient.hasText failed")
                require(clipClient.readText() == "jni-live-clipboard-🚀", "JniNvTransport ClipboardClient.readText failed")
                val bigText = "B".repeat(16 * 1024)
                clipClient.writeText(bigText)
                require(clipClient.readText() == bigText, "JniNvTransport 16 KiB BufferTooSmall resize failed")
                clipClient.clear()
                require(!clipClient.hasText(), "JniNvTransport ClipboardClient.clear failed")
            }

            // 6. Full live `JniNvTransport` stress suite over `HostCallbackBridge` under `-Xcheck:jni`:
            //    sync 16 KiB resize, invokeSyncDirect, async cross-thread complete (JniAsyncTable),
            //    200-iter cancel-vs-complete & sync-vs-cancel races, and re-entrant host callback.
            val jniSvc = 0x5231
            val jniNestedSvc = 0x5232
            val jniPendingId = java.util.concurrent.atomic.AtomicLong(0L)
            val jniNestedCalls = java.util.concurrent.atomic.AtomicInteger(0)
            val jniTxRef = java.util.concurrent.atomic.AtomicReference<JniNvTransport?>(null)
            NativeRuntime.setHostCallbackBridge(surface.handle(), object : NativeRuntime.HostCallbackBridge {
                override fun invoke(
                    serviceId: Int,
                    methodId: Int,
                    requestId: Long,
                    request: ByteArray,
                    outReply: Array<ByteArray?>,
                ): Int {
                    if (serviceId == jniNestedSvc && methodId == 1) {
                        jniNestedCalls.incrementAndGet()
                        outReply[0] = request
                        return 0
                    }
                    if (serviceId != jniSvc) return -4 // UNSUPPORTED
                    return when (methodId) {
                        1 -> { outReply[0] = request; 0 }
                        2 -> { jniPendingId.set(requestId); 1 } // PENDING
                        3 -> -3 // PERMISSION_DENIED
                        4 -> {
                            val nested = jniTxRef.get()!!.invokeSync(jniNestedSvc, 1, "jni-nested".toByteArray())
                            outReply[0] = nested
                            0
                        }
                        else -> -4
                    }
                }
                override fun publishChannel(channelId: Int, flags: Int, payload: ByteArray): Int = 0
            })
            try {
                JniNvTransport(surface.handle(), 303L).use { jniTx ->
                    jniTxRef.set(jniTx)
                    // Sync empty, 15 B, 16 KiB resize + DirectByteBuffer path
                    require(jniTx.invokeSync(jniSvc, 1, ByteArray(0)).isEmpty(), "JNI empty sync")
                    val m15 = "jni-hello-world".toByteArray()
                    require(jniTx.invokeSync(jniSvc, 1, m15).contentEquals(m15), "JNI 15 B sync")
                    val m16k = ByteArray(16 * 1024) { i -> ((i * 23 + 1) and 0xFF).toByte() }
                    require(jniTx.invokeSync(jniSvc, 1, m16k).contentEquals(m16k), "JNI 16 KiB resize")

                    val reqBuf = java.nio.ByteBuffer.allocateDirect(64).apply { put(m15); flip() }
                    val outBuf = java.nio.ByteBuffer.allocateDirect(64)
                    val outLen = IntArray(1)
                    val directRc = jniTx.invokeSyncDirect(jniSvc, 1, reqBuf, m15.size, outBuf, 64, outLen)
                    require(directRc == 0 && outLen[0] == m15.size, "JNI invokeSyncDirect mismatch: rc=$directRc len=${outLen[0]}")

                    // Error propagation
                    var sawDenied = false
                    try {
                        jniTx.invokeSync(jniSvc, 3, m15)
                    } catch (e: DirectException) {
                        sawDenied = e.statusCode() == WireCodec.ModStatus.PERMISSION_DENIED.code
                    }
                    require(sawDenied, "JNI PERMISSION_DENIED error propagation")

                    // Re-entrant host callback
                    val reOut = jniTx.invokeSync(jniSvc, 4, ByteArray(0))
                    require(String(reOut) == "jni-nested" && jniNestedCalls.get() == 1, "JNI re-entrant callback")

                    // Async Pending + background thread complete
                    val asyncLatch = java.util.concurrent.CountDownLatch(1)
                    val asyncStatus = AtomicInteger(-999)
                    val asyncPayload = AtomicReference<ByteArray?>()
                    val asyncReply = "jni-async-ok".toByteArray()
                    jniTx.invokeAsync(jniSvc, 2, m15) { st, pay ->
                        asyncStatus.set(st)
                        asyncPayload.set(pay)
                        asyncLatch.countDown()
                    }
                    val pid = jniPendingId.get()
                    require(pid != 0L, "JNI pending id must be non-zero")
                    Thread { NativeRuntime.completeHostRequest(surface.handle(), pid, 0, asyncReply) }.apply { start(); join(5_000) }
                    require(asyncLatch.await(5, java.util.concurrent.TimeUnit.SECONDS), "JNI async timeout")
                    require(asyncStatus.get() == 0 && asyncPayload.get()!!.contentEquals(asyncReply), "JNI async payload")

                    // 200-iter cancel-vs-complete stress race (Finding 3 JniAsyncTable regression)
                    for (iter in 0 until 200) {
                        jniPendingId.set(0L)
                        val fires = AtomicInteger(0)
                        val latch = java.util.concurrent.CountDownLatch(1)
                        val ch = jniTx.invokeAsync(jniSvc, 2, m15) { _, _ ->
                            fires.incrementAndGet()
                            latch.countDown()
                        }
                        val rid = jniPendingId.get()
                        require(rid != 0L, "JNI stress pending id")
                        val t1 = Thread { NativeRuntime.completeHostRequest(surface.handle(), rid, 0, asyncReply) }
                        val t2 = Thread { ch.cancel() }
                        t1.start(); t2.start()
                        t1.join(5_000); t2.join(5_000)
                        require(latch.await(5, java.util.concurrent.TimeUnit.SECONDS), "JNI stress timeout at $iter")
                        require(fires.get() == 1, "JNI callback must fire exactly once (got ${fires.get()} at $iter)")
                    }

                    // 200-iter sync-vs-cancel stress race under -Xcheck:jni
                    val stopSyncCancel = AtomicBoolean(false)
                    val cancelThread = Thread {
                        while (!stopSyncCancel.get()) {
                            NativeRuntime.cancelHostRequest(surface.handle(), 303L, 0L)
                        }
                    }.apply { start() }
                    repeat(200) {
                        require(jniTx.invokeSync(jniSvc, 1, m15).contentEquals(m15), "JNI sync-vs-cancel echo")
                    }
                    stopSyncCancel.set(true)
                    cancelThread.join(5_000)
                }
            } finally {
                NativeRuntime.setHostCallbackBridge(surface.handle(), null)
            }
        }

        // Android recreation: every Activity creation starts a fresh runtime and replays its launch
        // URL; the queue survives configuration changes and is cleared when the task really ends.
        fun freshRuntimeLabel(): String {
            var label = ""
            RuntimeSurface(12, 400f, 800f, 2f) { it.run() }.use { s ->
                s.setFrameConsumer { scene: SceneReader, _ ->
                    val t = scene.findTable(NvTables.Text.KEY)
                    if (t != null && scene.rowOf(t, 2) >= 0) label = scene.text(t, scene.rowOf(t, 2), NvTables.Text.TEXT)
                }
                require(s.attachApp(appSoPath, false) == NvRuntimeAbi.STATUS_OK, "attachApp failed: ${s.lastError()}")
                s.render()
            }
            return label
        }
        // (a) Rotation after the first runtime drained the launch URL: the fresh runtime gets it again.
        LinkingNative.release(true)
        require(LinkingNative.acquire(lnkOpener) == 0, "re-acquire failed")
        require(LinkingNative.deliverLaunch(12, "nv://launch/home") == 0, "replay failed")
        val afterRotation = freshRuntimeLabel()
        require(afterRotation.contains("launch_n=1 launch=nv://launch/home "), "recreated runtime lost the URL: $afterRotation")
        // (b) Rotation before any runtime drained it: the replay is idempotent (delivered once).
        require(LinkingNative.deliverLaunch(12, "nv://launch/early") == 0, "deliverLaunch failed")
        LinkingNative.release(true)
        require(LinkingNative.acquire(lnkOpener) == 0, "re-acquire failed")
        require(LinkingNative.deliverLaunch(12, "nv://launch/early") == 0, "replay failed")
        val undrained = freshRuntimeLabel()
        require(undrained.contains("launch_n=1 launch=nv://launch/early "), "undrained replay duplicated or lost: $undrained")
        // (b2) Targeting: a link for another surface (99) never reaches surface 12, and a finished
        //      Activity's undrained links are discarded with its surface.
        require(LinkingNative.deliver(99, "nv://other-activity") == 0, "deliver failed")
        require(freshRuntimeLabel().contains("launch_n=0 launch= "), "surface 12 drained surface 99's link")
        require(LinkingNative.deliver(12, "nv://dead") == 0, "deliver failed")
        LinkingNative.discardSurface(12)
        LinkingNative.discardSurface(99)
        require(freshRuntimeLabel().contains("launch_n=0 launch= "), "discarded surface still delivered")
        // (c) The task ended (not a configuration change): stale undrained links are cleared.
        require(LinkingNative.deliver(12, "nv://stale") == 0, "deliver failed")
        LinkingNative.release(false)
        require(LinkingNative.acquire(lnkOpener) == 0, "re-acquire failed")
        val afterExit = freshRuntimeLabel()
        require(afterExit.contains("launch_n=0 launch= "), "cleared queue leaked a stale URL: $afterExit")
        require(cameraCancels.get() >= 1, "expected camera cancel JNI thunk invocation, got ${cameraCancels.get()}")
        require(cameraTeardowns.get() >= 1, "expected surface-scoped camera teardown callback on RuntimeSurface close, got ${cameraTeardowns.get()}")
    } finally {
        hapReg.close()
        sysReg.close()
        LinkingNative.release(false)
        secReg.close()
        fsReg.close()
        clipReg.close()
        cameraReg.close()
        appSceneReg.close()
    }
    println("DirectFfiJniTest PASS (7 Kotlin JNI bridges + the Java/C++ Linking leaf incl. recreation + >20KiB payloads + cancel-on-reload + retained replay + -Xcheck:jni clean)")
}
