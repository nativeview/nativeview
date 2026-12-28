# Keep NV desktop-menu Android Direct-FFI bridge intact under R8/ProGuard.
-keep class io.github.nativeview.hybrid.DesktopMenuHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.DesktopMenuHostRegistration { *; }
