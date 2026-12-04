# Keep NV system-env Android adapters and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class io.github.nativeview.systemenv.** { *; }
-keep class io.github.nativeview.hybrid.SystemEnvHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.SystemEnvHostRegistration { *; }
