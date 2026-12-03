# Keep NVE haptics Android adapters and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class dev.nve.haptics.** { *; }
-keep class dev.nve.hybrid.HapticsHostBridge { native <methods>; }
-keep class dev.nve.hybrid.HapticsHostRegistration { *; }
