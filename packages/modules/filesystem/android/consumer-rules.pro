# Keep NVE filesystem Android adapters and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class dev.nve.filesystem.** { *; }
-keep class dev.nve.hybrid.FilesystemHostBridge { native <methods>; }
-keep class dev.nve.hybrid.FilesystemHostRegistration { *; }
