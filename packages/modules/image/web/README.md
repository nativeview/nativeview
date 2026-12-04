# `nve-image-web`

Web DOM & SSR leaf adapter (`packages/modules/image/web`, **Module leaf**) connecting `nve-image` (`nve.image` table) to `nve-backend-web` via `WebTableSystem`.

## Key Public API

- `ImageWebSystem`: `WebTableSystem` (`<img>` tag, sanitized `src` + `alt` attributes for SSR and live DOM, and `object-fit` / `image-rendering:pixelated` via `WebTableCaps::STRUCTURAL_CSS`).

```rust
use nve_backend_web::WebTableRegistry;
use nve_image_web::ImageWebSystem;

let mut registry = WebTableRegistry::new();
registry.register(ImageWebSystem);
```
