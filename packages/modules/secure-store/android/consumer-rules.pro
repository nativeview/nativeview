# Keep NV secure-store Android adapters and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class io.github.nativeview.securestore.** { *; }
-keep class io.github.nativeview.hybrid.SecureStoreHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.SecureStoreHostRegistration { *; }
