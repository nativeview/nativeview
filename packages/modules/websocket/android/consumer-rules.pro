# Keep NV WebSocket Android adapters and JNI Direct-FFI client intact under R8/ProGuard.
-keep class io.github.nativeview.websocket.** { *; }
-keep class io.github.nativeview.hybrid.WebSocketDirectClient { native <methods>; }
