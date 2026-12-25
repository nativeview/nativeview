# Keep NV updater Android Play leaf and JNI bridge intact under R8/ProGuard.
-keep class io.github.nativeview.updater.** { *; }
-keep class io.github.nativeview.hybrid.UpdaterDirectClient { native <methods>; }
-keep class io.github.nativeview.hybrid.UpdaterDirectConstants { *; }
