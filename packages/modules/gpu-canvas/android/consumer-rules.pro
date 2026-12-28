# Keep NV gpu-canvas Android JNI entrypoints and Direct-FFI bridge intact under R8/ProGuard.
-keep class io.github.nativeview.modules.gpu_canvas.GpuSurfaceNative { native <methods>; }
-keep class io.github.nativeview.hybrid.GpuSurfaceHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.GpuSurfaceHostRegistration { *; }
