# nativeview_flutter_test_support

Shared Flutter test utilities for NativeView backends, capability modules, and packs.

Provides a fake `NvCanvasController` (`FakeNvCanvasController`) and offscreen
rasterization / pixel assertion helpers (`rasterize`, `pixelAt`, `packRgba`,
`makeSolidPngBytes`), and re-exports the in-memory scene authoring API that tests
share with showcase apps: `SceneBuilder` and `TableShape` (`nativeview_host`), and
`InMemorySceneResources` plus the `Rect` / `NvSceneTree` builder extension
(`nativeview_flutter`).
