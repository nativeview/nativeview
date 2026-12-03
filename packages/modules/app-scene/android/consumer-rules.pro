# Keep NVE app-scene Android adapters and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class dev.nve.appscene.** { *; }
-keep class dev.nve.hybrid.AppSceneHostBridge { native <methods>; }
-keep class dev.nve.hybrid.AppSceneHostRegistration { *; }
