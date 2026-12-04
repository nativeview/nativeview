# Keep NV filesystem Android adapters and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class io.github.nativeview.filesystem.** { *; }
-keep class io.github.nativeview.hybrid.FilesystemHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.FilesystemHostRegistration { *; }
