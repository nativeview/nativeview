# Keep NVE clipboard Android adapters and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class dev.nve.clipboard.** { *; }
-keep class dev.nve.hybrid.ClipboardHostBridge { native <methods>; }
-keep class dev.nve.hybrid.ClipboardHostRegistration { *; }
