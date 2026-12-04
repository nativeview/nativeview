#import "NveAppleImageCache.h"
#include <nve_apple_image_core.h>

#import <QuartzCore/QuartzCore.h>
#import <dispatch/dispatch.h>

#include <nve/image/image_source.hpp>

#include <algorithm>
#include <utility>

namespace nve::image::apple {

namespace {

static_assert(NVE_APPLE_IMAGE_FIT_COVER == NVE_IMAGE_FIT_COVER, "ImageFit cover parity");
static_assert(NVE_APPLE_IMAGE_FIT_CONTAIN == NVE_IMAGE_FIT_CONTAIN, "ImageFit contain parity");
static_assert(NVE_APPLE_IMAGE_FIT_FILL == NVE_IMAGE_FIT_FILL, "ImageFit fill parity");
static_assert(NVE_APPLE_IMAGE_FIT_NONE == NVE_IMAGE_FIT_NONE, "ImageFit none parity");
static_assert(NVE_APPLE_IMAGE_FIT_SCALE_DOWN == NVE_IMAGE_FIT_SCALE_DOWN, "ImageFit scale_down parity");
static_assert(static_cast<uint32_t>(NVE_APPLE_MEMORY_PRESSURE_MODERATE) == static_cast<uint32_t>(NVE_MEMORY_PRESSURE_MODERATE),
              "MemoryPressure moderate parity");
static_assert(static_cast<uint32_t>(NVE_APPLE_MEMORY_PRESSURE_BACKGROUND) == static_cast<uint32_t>(NVE_MEMORY_PRESSURE_BACKGROUND),
              "MemoryPressure background parity");
static_assert(static_cast<uint32_t>(NVE_APPLE_MEMORY_PRESSURE_CRITICAL) == static_cast<uint32_t>(NVE_MEMORY_PRESSURE_CRITICAL),
              "MemoryPressure critical parity");

NveAppleImageFit to_core_fit(uint32_t fit) noexcept {
  return fit <= NVE_IMAGE_FIT_SCALE_DOWN ? static_cast<NveAppleImageFit>(fit) : NVE_APPLE_IMAGE_FIT_COVER;
}

NvePlatformImage * _Nullable wrap_cgimage(CGImageRef _Nullable cg, CGSize nat) {
  if (!cg) return nil;
  const size_t w = CGImageGetWidth(cg), h = CGImageGetHeight(cg);
  const CGFloat nw = nat.width > 0.0 ? nat.width : static_cast<CGFloat>(w);
  const CGFloat nh = nat.height > 0.0 ? nat.height : static_cast<CGFloat>(h);
#if TARGET_OS_OSX
  return [[NSImage alloc] initWithCGImage:cg size:NSMakeSize(nw, nh)];
#else
  (void)nh;
  return [UIImage imageWithCGImage:cg scale:nw > 0.0 ? std::max<CGFloat>(0.01, static_cast<CGFloat>(w) / nw) : 1.0 orientation:UIImageOrientationUp];
#endif
}

NvePlatformImage * _Nullable take_decoded(const NveAppleDecodedImage &d) {
  if (!d.image) return nil;
  NvePlatformImage *img = wrap_cgimage(d.image, d.natural_size);
  CGImageRelease(d.image);
  return img;
}

struct ReadyBox { void (^block)(NvePlatformImage * _Nullable); };
void ready_cb(void *ctx, NveAppleImageReadyStatus st, const NveAppleDecodedImage *img) {
  auto *b = static_cast<ReadyBox *>(ctx);
  if (!b || !b->block || st == NVE_APPLE_IMAGE_READY_FAILED) return;
  NvePlatformImage *w = (st == NVE_APPLE_IMAGE_READY_OK && img) ? wrap_cgimage(img->image, img->natural_size) : nil;
  void (^cb)(NvePlatformImage * _Nullable) = b->block;
  dispatch_async(dispatch_get_main_queue(), ^{ cb(w); });
}
void del_ready(void *ctx) { delete static_cast<ReadyBox *>(ctx); }
void gate_cb(void *ctx) { if (auto *fn = static_cast<std::function<void()> *>(ctx); fn && *fn) (*fn)(); }
void del_gate(void *ctx) { delete static_cast<std::function<void()> *>(ctx); }

}  // namespace

AppleImageCache::AppleImageCache(size_t max_entries, size_t max_bytes, std::function<void()> decode_gate) {
  NveAppleImageCacheConfig cfg{};
  cfg.max_entries = max_entries; cfg.max_bytes = max_bytes; cfg.register_global = true;
  if (decode_gate) {
    cfg.decode_gate = &gate_cb;
    cfg.gate_ctx = new std::function<void()>(std::move(decode_gate));
    cfg.gate_destroy = &del_gate;
  }
  core_ = nve_apple_image_cache_create(&cfg);
}

AppleImageCache::~AppleImageCache() { nve_apple_image_cache_destroy(core_); core_ = nullptr; }

NvePlatformImage * _Nullable AppleImageCache::image_for_source(std::string_view src) {
  return lookup_or_load_source(src, CGSizeZero, NVE_IMAGE_FIT_NONE, false, nil);
}

NvePlatformImage * _Nullable AppleImageCache::lookup_or_load_source(
    std::string_view src, CGSize target_px, uint32_t fit, bool async_allowed,
    void (^ _Nullable on_ready)(NvePlatformImage * _Nullable)) {
  if (!core_ || src.empty()) return nil;
  ReadyBox *b = (async_allowed && on_ready) ? new ReadyBox{[on_ready copy]} : nullptr;
  NveAppleDecodedImage out{};
  const bool hit = nve_apple_image_cache_lookup_or_load_source(
      core_, src.data(), src.size(), target_px, to_core_fit(fit), async_allowed && b,
      b ? &ready_cb : nullptr, b, b ? &del_ready : nullptr, &out);
  return hit ? take_decoded(out) : nil;
}

NvePlatformImage * _Nullable AppleImageCache::lookup_or_load_encoded(
    std::string_view key, NSData * _Nullable data, CGSize target_px, uint32_t fit, bool async_allowed,
    void (^ _Nullable on_ready)(NvePlatformImage * _Nullable)) {
  if (!core_ || key.empty() || !data || data.length == 0u) return nil;
  ReadyBox *b = (async_allowed && on_ready) ? new ReadyBox{[on_ready copy]} : nullptr;
  NveAppleDecodedImage out{};
  const bool hit = nve_apple_image_cache_lookup_or_load_encoded(
      core_, key.data(), key.size(), static_cast<const uint8_t *>(data.bytes), data.length,
      target_px, to_core_fit(fit), async_allowed && b, b ? &ready_cb : nullptr, b, b ? &del_ready : nullptr, &out);
  return hit ? take_decoded(out) : nil;
}

void AppleImageCache::trim_memory(NveMemoryPressureLevel lvl) noexcept {
  if (core_) nve_apple_image_cache_trim(core_, static_cast<NveAppleMemoryPressureLevel>(static_cast<uint8_t>(lvl)));
}
void AppleImageCache::clear() noexcept { if (core_) nve_apple_image_cache_clear(core_); }
void AppleImageCache::drain() noexcept { if (core_) (void)nve_apple_image_cache_drain(core_); }
size_t AppleImageCache::size() const noexcept { return core_ ? nve_apple_image_cache_stats(core_).count : 0u; }
size_t AppleImageCache::total_bytes() const noexcept { return core_ ? nve_apple_image_cache_stats(core_).total_bytes : 0u; }
size_t AppleImageCache::capacity() const noexcept { return core_ ? nve_apple_image_cache_stats(core_).max_entries : 0u; }
size_t AppleImageCache::max_bytes() const noexcept { return core_ ? nve_apple_image_cache_stats(core_).max_bytes : 0u; }
uint64_t AppleImageCache::generation() const noexcept { return core_ ? nve_apple_image_cache_stats(core_).generation : 0u; }

void trim_all_image_caches(NveMemoryPressureLevel lvl) noexcept {
  nve_apple_image_cache_trim_all(static_cast<NveAppleMemoryPressureLevel>(static_cast<uint8_t>(lvl)));
}
size_t live_image_cache_count() noexcept { return nve_apple_image_cache_live_count(); }
uint16_t quantize_image_bucket(uint32_t px) noexcept { return nve_apple_image_quantize_bucket(px); }
uint32_t parse_image_fit(std::string_view raw) noexcept {
  return static_cast<uint32_t>(nve_apple_image_parse_fit(raw.data(), raw.size()));
}
bool is_tiny_encoded(NSData * _Nullable d) {
  return d && d.length > 0u && nve_apple_image_is_tiny_encoded(static_cast<const uint8_t *>(d.bytes), d.length);
}
std::string encoded_bytes_cache_key(std::span<const uint8_t> bytes) {
  return nve::image::image_cache_key(nve::image::ImageSource::from_encoded(bytes));
}
NvePlatformImage * _Nullable decode_image_data(NSData * _Nullable data) {
  return decode_image_data_scaled(data, CGSizeZero, NVE_IMAGE_FIT_NONE, nullptr, nullptr, nullptr);
}
NvePlatformImage * _Nullable decode_image_data_scaled(
    NSData * _Nullable data, CGSize target_px, uint32_t fit,
    size_t * _Nullable out_bytes, uint16_t * _Nullable out_bucket, bool * _Nullable out_is_natural) {
  NveAppleDecodedImage res{};
  if (data && data.length > 0u) {
    (void)nve_apple_image_decode_data(static_cast<const uint8_t *>(data.bytes), data.length, target_px, to_core_fit(fit), -1, &res);
  }
  if (out_bytes) *out_bytes = res.byte_count;
  if (out_bucket) *out_bucket = res.bucket_px;
  if (out_is_natural) *out_is_natural = res.is_natural_size;
  return take_decoded(res);
}

void apply_image_fit(NvePlatformImageView * _Nullable v, uint32_t fit, float border_radius) {
  if (!v) return;
  const BOOL hasR = border_radius > 0.0f;
#if TARGET_OS_OSX
  v.wantsLayer = YES; v.imageAlignment = NSImageAlignCenter;
  if (fit == NVE_IMAGE_FIT_COVER) { v.imageScaling = NSImageScaleProportionallyUpOrDown; v.layer.contentsGravity = kCAGravityResizeAspectFill; v.layer.masksToBounds = YES; }
  else if (fit == NVE_IMAGE_FIT_CONTAIN) { v.imageScaling = NSImageScaleProportionallyUpOrDown; v.layer.contentsGravity = kCAGravityResizeAspect; v.layer.masksToBounds = hasR; }
  else if (fit == NVE_IMAGE_FIT_FILL) { v.imageScaling = NSImageScaleAxesIndependently; v.layer.contentsGravity = kCAGravityResize; v.layer.masksToBounds = hasR; }
  else if (fit == NVE_IMAGE_FIT_SCALE_DOWN) { v.imageScaling = NSImageScaleProportionallyDown; v.layer.contentsGravity = kCAGravityCenter; v.layer.masksToBounds = YES; }
  else { v.imageScaling = NSImageScaleNone; v.layer.contentsGravity = kCAGravityCenter; v.layer.masksToBounds = YES; }
#else
  if (fit == NVE_IMAGE_FIT_COVER) { v.contentMode = UIViewContentModeScaleAspectFill; v.clipsToBounds = YES; }
  else if (fit == NVE_IMAGE_FIT_CONTAIN) { v.contentMode = UIViewContentModeScaleAspectFit; v.clipsToBounds = hasR; }
  else if (fit == NVE_IMAGE_FIT_FILL) { v.contentMode = UIViewContentModeScaleToFill; v.clipsToBounds = hasR; }
  else if (fit == NVE_IMAGE_FIT_NONE) { v.contentMode = UIViewContentModeCenter; v.clipsToBounds = YES; }
  else {
    const CGSize img = v.image.size, box = v.bounds.size;
    const auto placement = nve::media_fit::unclipped_image_dest_rect(
        static_cast<float>(box.width), static_cast<float>(box.height),
        static_cast<float>(img.width), static_cast<float>(img.height), NVE_IMAGE_FIT_SCALE_DOWN);
    const bool shrunk = placement && ((*placement)[2] < static_cast<float>(img.width) - 0.5f ||
                                      (*placement)[3] < static_cast<float>(img.height) - 0.5f);
    v.contentMode = shrunk ? UIViewContentModeScaleAspectFit : UIViewContentModeCenter;
    v.clipsToBounds = YES;
  }
#endif
}

NvePlatformImage * _Nullable issue_image_request(std::shared_ptr<const ImageRequest> req, ImageSink _Nonnull sink) {
  ImageSink retained = [sink copy];
  void (^on_ready)(NvePlatformImage * _Nullable) = ^(NvePlatformImage * _Nullable image) {
    if (image) { retained(image); return; }
    if (!retained(nil)) return;
    if (NvePlatformImage *imm = issue_image_request(req, retained)) retained(imm);
  };
  if (req->encoded) {
    const auto cache = req->encoded_cache.lock();
    return cache ? cache->lookup_or_load_encoded(req->encoded_key, req->encoded, req->target_px, req->fit, true, on_ready) : nil;
  }
  return shared_image_cache().lookup_or_load_source(req->url, req->target_px, req->fit, true, on_ready);
}

AppleImageCache &shared_image_cache() {
  static AppleImageCache *kShared = new AppleImageCache(128u, kDefaultAppleImageCacheBytes);
  return *kShared;
}

}  // namespace nve::image::apple
