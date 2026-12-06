# `nativeview-image-skia`

Skia direct-paint leaf adapter (`packages/modules/image/skia`, **Module leaf**) connecting `nativeview-image` (`nv.image` table + `ImageCache`) to `nativeview-backend-skia` via `SkiaTableSystem::draw_direct` and presenter-owned `DirectPluginCache`.

## Key Public API

- `ImageSkiaSystem`: `SkiaTableSystem` (`SkiaPaintPhase::BeforeBorders`, `paints_directly() == true`)
- `ImagePresenterCache` & `ImageCacheStats`: per-presenter bounded `SlabLru` GPU/CPU `skia_safe::Image` cache + lock-free per-node `ImageSlotHandle` fast path
- `SkiaImageResourceDecoder` & `register_skia_image_decoder`: idempotent `ResourceDecoder` registered onto `nativeview-image`'s `DecoderChain`, backed by `skia_safe::Codec` (JPEG, WebP, GIF, etc.)

```rust
use nativeview_backend_skia::SkiaTableRegistry;
use nativeview_image_skia::ImageSkiaSystem;

let mut registry = SkiaTableRegistry::new();
registry.register(ImageSkiaSystem::new());
```
