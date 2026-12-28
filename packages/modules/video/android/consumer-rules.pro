# Keep NV video Android adapters and Direct-FFI JNI bridge intact under R8/ProGuard.
-keep class io.github.nativeview.video.** { *; }
-keep class io.github.nativeview.hybrid.VideoHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.VideoHostRegistration { *; }
