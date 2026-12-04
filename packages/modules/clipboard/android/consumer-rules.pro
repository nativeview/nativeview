# Keep NV clipboard Android adapters and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class io.github.nativeview.clipboard.** { *; }
-keep class io.github.nativeview.hybrid.ClipboardHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.ClipboardHostRegistration { *; }
