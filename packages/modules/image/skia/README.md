# `nve-image-skia`

Skia direct-paint leaf adapter (`packages/modules/image/skia`, **Module leaf**) connecting `nve-image` (`nve.image` table + `ImageCache`) to `nve-backend-skia` via `SkiaTableSystem::draw_direct` and presenter-owned `DirectPluginCache`.

## Key Public API

- `ImageSkiaSystem`: `SkiaTableSystem` (`SkiaPaintPhase::BeforeBorders`, `paints_directly() == true`)
- `ImagePresenterCache` & `ImageCacheStats`: per-presenter bounded `SlabLru` GPU/CPU `skia_safe::Image` cache + lock-free per-node `ImageSlotHandle` fast path
- `register_skia_image_decoder`: idempotent `nve_image::register_image_decoder` hook backed by `skia_safe::Codec` (JPEG, WebP, GIF, etc.)

```rust
use nve_backend_skia::SkiaTableRegistry;
use nve_image_skia::ImageSkiaSystem;

let mut registry = SkiaTableRegistry::new();
registry.register(ImageSkiaSystem::new());
```
