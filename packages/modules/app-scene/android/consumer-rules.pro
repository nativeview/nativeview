# Keep NV app-scene Android adapters and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class io.github.nativeview.appscene.** { *; }
-keep class io.github.nativeview.hybrid.AppSceneHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.AppSceneHostRegistration { *; }
