# Keep NV permissions Android adapters and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class io.github.nativeview.permissions.** { *; }
-keep class io.github.nativeview.hybrid.PermissionsHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.PermissionsHostRegistration { *; }
