# Paint effects

Import `TypedStylePaintExt` to apply drop shadows, geometric backgrounds, fade masks,
and backdrop filters. Applications using the `nativeview` Web preset can import it
from `nativeview::modules::paint_effects`. The preset installs CSS rendering for DOM
and server-side output.

```rust
use nativeview::modules::paint_effects::{PaintEffectPatchExt, TypedStylePaintExt};
use nativeview::style::TypedStyle;
use nativeview::tables::media::MediaQuery;

let style = TypedStyle::new()
    .backdrop_filter(14.0, 1.8)
    .at_with(MediaQuery::max_width(720), |patch| patch.backdrop_blur(0.0));
```

With a standalone `WebBackend`, call
`nativeview_paint_effects_web::register_paint_effects_web(backend.table_registry_mut())`
before rendering. Enable the `style` feature on `nativeview-paint-effects` to use the
`TypedStyle` builders directly.
