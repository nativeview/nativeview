# Paint effects

Import `TypedStylePaintExt` to give a node a repeating geometric background (dots, grid,
stripes, rings) and a linear fade mask. Applications using the `nativeview` Web preset can
import it from `nativeview::modules::paint_effects`. The preset installs CSS rendering for DOM
and server-side output.

```rust
use nativeview::modules::paint_effects::TypedStylePaintExt;
use nativeview::style::TypedStyle;
use nativeview_abi::ColorRgba;

let style = TypedStyle::new()
    .pattern_dots(12.0, 1.5, ColorRgba::rgba(15, 23, 42, 40))
    .mask_fade(180.0, 0.0, 0.6);
```

With a standalone `WebBackend`, call
`nativeview_paint_effects_web::register_paint_effects_web(backend.table_registry_mut())`
before rendering. Enable the `style` feature on `nativeview-paint-effects` to use the
`TypedStyle` builders directly.

Drop shadows and backdrop filters are core style properties (`TypedStyle::drop_shadow`,
`TypedStyle::backdrop_blur`, `TypedStyle::filter`), rendered on every host.
