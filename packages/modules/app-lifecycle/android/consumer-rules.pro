# Keep NV app-lifecycle Android adapters, WorkManager worker, and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class io.github.nativeview.app_lifecycle.** { *; }
-keep class io.github.nativeview.hybrid.AppLifecycleHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.AppLifecycleHostRegistration { *; }
