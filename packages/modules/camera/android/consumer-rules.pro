# Keep opt-in NVE camera adapters and JNI Direct-FFI bridges intact under R8/ProGuard.
-keep class dev.nve.camera.** { *; }
-keep class dev.nve.hybrid.CameraHostBridge { native <methods>; }
-keep class dev.nve.hybrid.CameraHostRegistration { *; }
