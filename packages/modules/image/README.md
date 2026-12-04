# `nve-image`

Standalone opt-in NVE image capability module (`packages/modules/image`).

Provides:
- `Image` (`nve.image`) sparse word table (7 words) and `ImageSrc` (`nve.res.image_src`) flat resource codec.
- `IMAGE_CACHE_POLICY` (`nve_policy!`) and quantized half-octave decode-bucket math.
- Pure-Rust bounded LRU `ImageCache` with PNG/data-URI decoders and pluggable `ImageDecodeHook`.
- Inbound `nve_image_cache_*` C ABI (`c_api`, behind `--features c-api`) with generated C header `nve_image_cache_abi.generated.h`.
- Header-only C++20 (`cxx/`) and pure-Dart (`dart/`) `nve.res.image_src` codecs.
