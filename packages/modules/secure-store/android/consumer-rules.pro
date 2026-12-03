# Keep NVE secure-store Android adapters and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class dev.nve.securestore.** { *; }
-keep class dev.nve.hybrid.SecureStoreHostBridge { native <methods>; }
-keep class dev.nve.hybrid.SecureStoreHostRegistration { *; }
