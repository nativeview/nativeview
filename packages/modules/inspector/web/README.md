# `nativeview-inspector-web`

Web `DomOverlayLayer` leaf for the Native View Engine visual layout inspector.

Implements `nativeview_backend_web::DomOverlayLayer` on `WebInspectorState` and
`WebBackendInspectorExt` on `WebBackend`, attaching an isolated ShadowRoot HUD,
hover/pin picker, and paint-flash overlay on `wasm32` with zero overhead (`8 B` /
1 branch) when disabled.
