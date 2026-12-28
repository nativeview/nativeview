# Keep NV location Android adapters and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class io.github.nativeview.location.** { *; }
-keep class io.github.nativeview.hybrid.LocationHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.LocationHostRegistration { *; }
