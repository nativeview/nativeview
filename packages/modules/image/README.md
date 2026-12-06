# `nativeview-image`

Standalone opt-in NV image capability module (`packages/modules/image`).

Provides:
- `Image` (`nv.image`) sparse word table (7 words) and `ImageSrc` (`nv.res.image_src`) flat resource codec.
- `IMAGE_CACHE_POLICY` (`nv_policy!`) and quantized half-octave decode-bucket math.
- Pure-Rust bounded LRU `ImageCache` with PNG/data-URI decoders and pluggable `ResourceDecoder` / `AssetSource` chains.
- Inbound `nv_image_cache_*` C ABI (`c_api`, behind `--features c-api`) with generated C header `nv_image_cache_abi.generated.h`.
- Header-only C++20 (`cxx/`) and pure-Dart (`dart/`) `nv.res.image_src` codecs.
