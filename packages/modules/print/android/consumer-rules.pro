# Keep NV print Android adapters and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class io.github.nativeview.print.** { *; }
-keep class io.github.nativeview.hybrid.PrintHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.PrintHostRegistration { *; }
