# `nativeview-svg-tui`

Terminal (`TuiBackend`) leaf adapter for `nativeview-svg` (`nv.svg`).

Replays validated `nv.res.svg_picture` flat op streams (`SvgPictureView::visit_ops`) through
`tiny-skia` (`PathBuilder`, winding and even-odd fills, strokes with caps/joins/dashes, linear and
two-point radial gradients, clip masks, isolated opacity layers, `currentColor` tinting, and RTL
mirroring), caches the rendered RGBA8 buffers in a byte-budgeted `SlabLru` cache, and presents
them via `TuiPainter::paint_raster_keyed`.

## Usage

```rust
use nativeview_backend_tui::TuiBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_svg::{Svg, SvgPicture};
use nativeview_tables::tables::Layout;

let mut backend = TuiBackend::new(24, 8);
nativeview_svg_tui::register_on(&mut backend);

let icon = SvgPicture::from_stroked_paths(24.0, 24.0, 2.0, &["M5 13l4 4L19 7"]);
let mut store = NodeStore::new();
let mut changes = ChangeSet::default();
let mut tx = store.tx();
let node = tx.create();
tx.set_children(NodeId::ROOT, &[node]);
tx.edit::<Layout>(node)
    .width(Length::points(6.0 * 8.0))
    .height(Length::points(3.0 * 16.0));
tx.edit::<Svg>(node)
    .picture(Some(&icon))
    .tint(Some(Rgba::rgb(34, 197, 94)));
tx.commit_into(&mut changes);
```

## Components

- `SvgTuiSystem`: `TuiTableSystem` painting `nv.svg` nodes via `tiny-skia` and `PixelPresenter`.
- `SvgTuiCache`: bounded `SlabLru` cache keyed by `(content_hash, tint, rtl, px_w, px_h)`.
- `SvgTuiMeasureHook`: `LeafMeasureHook` sizing `nv.svg` nodes from `viewBox` snapped to terminal
  cell multiples.
- `register_on` / `register_on_with_cache` / `register_on_registry`: registration helpers.
