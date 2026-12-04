# Keep NV haptics Android adapters and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class io.github.nativeview.haptics.** { *; }
-keep class io.github.nativeview.hybrid.HapticsHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.HapticsHostRegistration { *; }
