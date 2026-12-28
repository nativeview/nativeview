# Keep NV sensors Android adapters and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class io.github.nativeview.sensors.** { *; }
-keep class io.github.nativeview.hybrid.SensorsHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.SensorsHostRegistration { *; }
