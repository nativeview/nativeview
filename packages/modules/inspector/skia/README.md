# `nativeview-inspector-skia`

Skia `PaintLayer` leaf for the Native View Engine visual layout inspector.

Provides `SkiaInspector` (`8 B` / 1 branch when disabled, 0 steady-state heap
allocations when active), `InspectorOverlayList` (implementing
`nativeview_backend_skia::PaintLayer`), box-model/stacking-context/warning overlay
building, and Skia canvas rendering.
