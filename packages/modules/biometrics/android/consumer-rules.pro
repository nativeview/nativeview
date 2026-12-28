# Keep NV biometrics Android adapters and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class io.github.nativeview.biometrics.** { *; }
-keep class io.github.nativeview.hybrid.BiometricsHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.BiometricsHostRegistration { *; }
