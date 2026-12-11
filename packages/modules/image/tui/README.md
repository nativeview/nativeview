# `nativeview-image-tui`

Terminal (`TuiBackend`) leaf adapter for `nativeview-image` (`nv.image`).

Decodes `nv.image` sources through `ImageCache`, applies `ImageFit` (`Fill`, `Contain`, `Cover`,
`None`, `ScaleDown`), `ImageSampling` (`Nearest`, `Linear`, `Auto`, `High`), and `SrcIn` tinting,
and submits the resulting RGBA8 pixels to `TuiPainter::paint_raster_keyed` (Kitty `U=1` Unicode
placeholders, iTerm2 `OSC 1337`, Sixel, or Unicode half-block/quadrant/sextant/braille fallback).
Displays loading and broken/alt-text frames when an image is pending or unavailable.

## Usage

```rust
use std::sync::Arc;
use nativeview_backend_tui::TuiBackend;
use nativeview_image::{encode_rgba_png, Image, ImageCache, ImageFit, ImageSrc};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;

let mut backend = TuiBackend::new(24, 8);
let cache = Arc::new(ImageCache::new(32, 4 * 1024 * 1024));
nativeview_image_tui::register_on_with_cache(&mut backend, cache);

let png = encode_rgba_png(2, 2, &[220, 60, 40, 255].repeat(4)).expect("png");
let mut store = NodeStore::new();
let mut changes = ChangeSet::default();
let mut tx = store.tx();
let img = tx.create();
tx.set_children(NodeId::ROOT, &[img]);
tx.edit::<Layout>(img)
    .width(Length::points(8.0 * 8.0))
    .height(Length::points(4.0 * 16.0));
tx.edit::<Image>(img)
    .src(Some(&ImageSrc::EncodedBytes(Arc::from(png))))
    .alt("Red square")
    .fit(ImageFit::Contain);
tx.commit_into(&mut changes);
```

## Components

- `ImageTuiSystem`: `TuiTableSystem` painting `nv.image` nodes in `PluginPaintPhase::BeforeBorders`.
- `ImageTuiMeasureHook`: `LeafMeasureHook` sizing `nv.image` nodes from `intrinsic_width` /
  `intrinsic_height` snapped to terminal cell multiples.
- `register_on` / `register_on_with_cache` / `register_on_registry`: registration helpers for
  `TuiBackend` and `TuiTableRegistry`.
