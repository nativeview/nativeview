# Keep opt-in NV Flutter WebView plugin and @JavascriptInterface bridge intact under R8/ProGuard.
-keep class io.github.nativeview.webview.flutter.** { *; }
-keepclassmembers class io.github.nativeview.webview.flutter.** {
    @android.webkit.JavascriptInterface <methods>;
}
