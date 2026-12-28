# Keep NV network Android adapters and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class io.github.nativeview.network.** { *; }
-keep class io.github.nativeview.hybrid.NetworkHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.NetworkHostRegistration { *; }
