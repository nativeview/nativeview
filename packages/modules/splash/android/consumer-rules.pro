# Keep the splash host leaf, which the generated JNI registration calls by name, intact under R8.
-keep class io.github.nativeview.splash.** { *; }
-keep class io.github.nativeview.hybrid.SplashHostBridge { native <methods>; }
