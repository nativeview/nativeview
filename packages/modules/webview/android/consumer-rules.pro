# Keep NV webview Android adapters and Direct-FFI JNI bridge intact under R8/ProGuard.
-keep class io.github.nativeview.webview.** { *; }
-keep class io.github.nativeview.hybrid.WebViewHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.WebViewHostRegistration { *; }
