# Keep opt-in NV camera adapters and JNI Direct-FFI bridges intact under R8/ProGuard.
-keep class io.github.nativeview.camera.** { *; }
-keep class io.github.nativeview.hybrid.CameraHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.CameraHostRegistration { *; }
