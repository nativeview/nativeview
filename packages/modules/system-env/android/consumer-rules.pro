# Keep NVE system-env Android adapters and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class dev.nve.systemenv.** { *; }
-keep class dev.nve.hybrid.SystemEnvHostBridge { native <methods>; }
-keep class dev.nve.hybrid.SystemEnvHostRegistration { *; }
