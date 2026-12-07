# `nativeview-blur-skia`

Skia `SkiaTableSystem` leaf for `nativeview-blur` (`nv.blur_surface`).

Renders live backdrop Gaussian blur through `skia_safe::canvas::SaveLayerRec::backdrop` and `skia_safe::image_filters::blur` in `SkiaPaintPhase::BeforeBorders` (clipping to circular `border_radius` or `CornerCurve::Continuous` squircles) so background content behind the node is blurred while borders and foreground children render sharp on top.

## Usage

```rust,no_run
use nativeview_backend_skia::SkiaBackend;
use nativeview_blur_skia::BlurSkiaSystem;

let mut backend = SkiaBackend::new();
backend.register_table_system(BlurSkiaSystem::new());
```
