# `nve-resources`

Shared resource caching, image-decode policy, and X9 C ABI for Native View Engine.

Provides the byte-bounded quantized-LRU `ImageCache`, the thread-safe `NveImageCache`
C ABI (`nve_image_cache_*`) consumed by desktop and mobile native hosts, and optional
pure-Rust fallback image decoders (`feature = "decode"`).
