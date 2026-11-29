#import "NveAppleImageCache.h"

#import <ImageIO/ImageIO.h>
#import <QuartzCore/QuartzCore.h>
#import <dispatch/dispatch.h>

#include <algorithm>
#include <array>
#include <cctype>
#include <cmath>
#include <list>
#include <mutex>
#include <string>
#include <unordered_map>
#include <unordered_set>
#include <utility>
#include <vector>

namespace nve::apple {

namespace {

constexpr uint32_t kSmallIconNaturalThresholdPx = 256u;
constexpr size_t kSyncInlineDecodeMaxBytes = 4096u;
constexpr size_t kMaxPendingDecodeJobs = 64u;
constexpr long kMaxConcurrentDecoders = 4;
constexpr std::array<uint16_t, 13> kImageDecodeBuckets = {
    32, 64, 96, 128, 192, 256, 384, 512, 768, 1024, 1536, 2048, 4096,
};

std::string ascii_lower(std::string_view sv) {
  std::string out;
  out.reserve(sv.size());
  for (unsigned char ch : sv) {
    out.push_back(static_cast<char>(std::tolower(ch)));
  }
  return out;
}

bool starts_with_icase(std::string_view text, std::string_view prefix) noexcept {
  if (text.size() < prefix.size()) {
    return false;
  }
  for (size_t i = 0; i < prefix.size(); ++i) {
    if (std::tolower(static_cast<unsigned char>(text[i])) !=
        std::tolower(static_cast<unsigned char>(prefix[i]))) {
      return false;
    }
  }
  return true;
}

uint16_t compute_target_bucket(CGSize natural_size, CGSize target_px, ImageResizeMode mode) noexcept {
  const double nw = natural_size.width;
  const double nh = natural_size.height;
  if (nw <= 0.0 || nh <= 0.0) {
    return 0u;
  }
  const double nat_max = std::max(nw, nh);
  if (nat_max <= static_cast<double>(kSmallIconNaturalThresholdPx) || mode == ImageResizeMode::Center) {
    return 0u;
  }
  if (target_px.width <= 0.0 || target_px.height <= 0.0) {
    return 0u;
  }
  const double sx = target_px.width / nw;
  const double sy = target_px.height / nh;
  const double scale =
      (mode == ImageResizeMode::Cover || mode == ImageResizeMode::Stretch) ? std::max(sx, sy) : std::min(sx, sy);
  if (!std::isfinite(scale) || scale >= 1.0) {
    return 0u;
  }
  const uint32_t needed = static_cast<uint32_t>(std::ceil(std::max(1.0, nat_max * scale)));
  if (needed >= static_cast<uint32_t>(std::ceil(nat_max))) {
    return 0u;
  }
  return quantize_image_bucket(needed);
}

CGSize natural_pixel_size(CGImageSourceRef source) {
  if (source == nullptr) {
    return CGSizeZero;
  }
  CFDictionaryRef props = CGImageSourceCopyPropertiesAtIndex(source, 0, nullptr);
  if (props == nullptr) {
    return CGSizeZero;
  }
  CGFloat w = 0.0;
  CGFloat h = 0.0;
  int orientation = 1;
  CFNumberRef w_num = static_cast<CFNumberRef>(CFDictionaryGetValue(props, kCGImagePropertyPixelWidth));
  CFNumberRef h_num = static_cast<CFNumberRef>(CFDictionaryGetValue(props, kCGImagePropertyPixelHeight));
  CFNumberRef o_num = static_cast<CFNumberRef>(CFDictionaryGetValue(props, kCGImagePropertyOrientation));
  if (w_num != nullptr) {
    double v = 0.0;
    if (CFNumberGetValue(w_num, kCFNumberDoubleType, &v)) w = static_cast<CGFloat>(v);
  }
  if (h_num != nullptr) {
    double v = 0.0;
    if (CFNumberGetValue(h_num, kCFNumberDoubleType, &v)) h = static_cast<CGFloat>(v);
  }
  if (o_num != nullptr) {
    CFNumberGetValue(o_num, kCFNumberIntType, &orientation);
  }
  CFRelease(props);
  if (w <= 0.0 || h <= 0.0) {
    return CGSizeZero;
  }
  if (orientation >= 5 && orientation <= 8) {
    return CGSizeMake(h, w);
  }
  return CGSizeMake(w, h);
}

NvePlatformImage * _Nullable wrap_cgimage_preserving_natural_size(CGImageRef cg, CGSize natural_size) {
  if (cg == nullptr) {
    return nil;
  }
  const size_t cg_w = CGImageGetWidth(cg);
  const size_t cg_h = CGImageGetHeight(cg);
  if (cg_w == 0u || cg_h == 0u) {
    return nil;
  }
  const CGFloat nat_w = natural_size.width > 0.0 ? natural_size.width : static_cast<CGFloat>(cg_w);
  const CGFloat nat_h = natural_size.height > 0.0 ? natural_size.height : static_cast<CGFloat>(cg_h);
#if TARGET_OS_OSX
  return [[NSImage alloc] initWithCGImage:cg size:NSMakeSize(nat_w, nat_h)];
#else
  // `UIImage.size` is `(CGImageGetWidth / scale, CGImageGetHeight / scale)`. Choosing
  // `scale = cg_w / nat_w` preserves exact natural point size for `Center` and `ScaleDown`.
  const CGFloat scale = nat_w > 0.0 ? std::max<CGFloat>(0.01, static_cast<CGFloat>(cg_w) / nat_w) : 1.0;
  return [UIImage imageWithCGImage:cg scale:scale orientation:UIImageOrientationUp];
#endif
}

struct DecodedAppleImage {
  NvePlatformImage *image = nil;
  size_t bytes = 0u;
  uint16_t bucket = 0u;
  bool is_natural = true;
};

DecodedAppleImage decode_cg_image_source(
    CGImageSourceRef source,
    CGSize target_size_px,
    ImageResizeMode mode) {
  DecodedAppleImage out{};
  if (source == nullptr) {
    return out;
  }
  const CGSize natural = natural_pixel_size(source);
  const uint16_t bucket = compute_target_bucket(natural, target_size_px, mode);
  const double nat_max = std::max(natural.width, natural.height);
  const bool should_downscale = bucket > 0u && (nat_max <= 0.0 || static_cast<double>(bucket) < nat_max);

  CGImageRef cg = nullptr;
  if (should_downscale) {
    NSDictionary *opts = @{
      (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways : @YES,
      (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform : @YES,
      (__bridge NSString *)kCGImageSourceShouldCacheImmediately : @YES,
      (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize : @(bucket),
    };
    cg = CGImageSourceCreateThumbnailAtIndex(source, 0, (__bridge CFDictionaryRef)opts);
  }
  if (cg == nullptr) {
    NSDictionary *opts = @{
      (__bridge NSString *)kCGImageSourceShouldCacheImmediately : @YES,
    };
    cg = CGImageSourceCreateImageAtIndex(source, 0, (__bridge CFDictionaryRef)opts);
  }
  if (cg == nullptr) {
    return out;
  }

  const size_t cg_w = CGImageGetWidth(cg);
  const size_t cg_h = CGImageGetHeight(cg);
  if (cg_w == 0u || cg_h == 0u) {
    CGImageRelease(cg);
    return out;
  }
  const size_t row_bytes = CGImageGetBytesPerRow(cg);
  out.bytes = std::max<size_t>(1u, row_bytes * cg_h);
  const bool is_nat =
      !should_downscale ||
      (natural.width > 0.0 && natural.height > 0.0 &&
       static_cast<CGFloat>(cg_w) >= natural.width &&
       static_cast<CGFloat>(cg_h) >= natural.height);
  out.is_natural = is_nat;
  out.bucket = is_nat ? 0u : bucket;
  out.image = wrap_cgimage_preserving_natural_size(cg, natural);
  CGImageRelease(cg);
  return out;
}

DecodedAppleImage decode_data_scaled_internal(
    NSData * _Nullable data,
    CGSize target_size_px,
    ImageResizeMode mode) {
  if (data == nil || data.length == 0u) {
    return {};
  }
  @autoreleasepool {
    NSDictionary *src_opts = @{(__bridge NSString *)kCGImageSourceShouldCache : @NO};
    CGImageSourceRef source =
        CGImageSourceCreateWithData((__bridge CFDataRef)data, (__bridge CFDictionaryRef)src_opts);
    if (source == nullptr) {
      return {};
    }
    DecodedAppleImage out = decode_cg_image_source(source, target_size_px, mode);
    CFRelease(source);
    return out;
  }
}

DecodedAppleImage decode_source_scaled_internal(
    std::string_view src,
    CGSize target_size_px,
    ImageResizeMode mode) {
  if (src.empty()) {
    return {};
  }
  @autoreleasepool {
    if (starts_with_icase(src, "data:")) {
      const size_t comma = src.find(',');
      if (comma == std::string_view::npos || comma + 1u >= src.size()) {
        return {};
      }
      const std::string header = ascii_lower(src.substr(0u, comma));
      if (header.find("data:image/") != 0u || header.find(";base64") == std::string::npos) {
        return {};
      }
      const std::string_view payload = src.substr(comma + 1u);
      NSString *b64 = [[NSString alloc] initWithBytes:payload.data()
                                               length:payload.size()
                                             encoding:NSASCIIStringEncoding];
      if (b64 == nil || b64.length == 0u) {
        return {};
      }
      NSData *decoded =
          [[NSData alloc] initWithBase64EncodedString:b64
                                              options:NSDataBase64DecodingIgnoreUnknownCharacters];
      return decode_data_scaled_internal(decoded, target_size_px, mode);
    }

    if (starts_with_icase(src, "file://")) {
      NSString *urlStr = [[NSString alloc] initWithBytes:src.data()
                                                  length:src.size()
                                                encoding:NSUTF8StringEncoding];
      if (urlStr == nil) {
        return {};
      }
      NSURL *url = [NSURL URLWithString:urlStr];
      if (url == nil || !url.isFileURL) {
        const std::string_view rawPath = src.substr(7u);
        NSString *pathStr = [[NSString alloc] initWithBytes:rawPath.data()
                                                     length:rawPath.size()
                                                   encoding:NSUTF8StringEncoding];
        url = pathStr != nil ? [NSURL fileURLWithPath:pathStr] : nil;
      }
      if (url == nil || !url.isFileURL) {
        return {};
      }
      NSDictionary *src_opts = @{(__bridge NSString *)kCGImageSourceShouldCache : @NO};
      CGImageSourceRef source =
          CGImageSourceCreateWithURL((__bridge CFURLRef)url, (__bridge CFDictionaryRef)src_opts);
      if (source == nullptr) {
        return {};
      }
      DecodedAppleImage out = decode_cg_image_source(source, target_size_px, mode);
      CFRelease(source);
      return out;
    }
  }
  return {};
}

std::string make_cache_key(std::string_view src_key, uint16_t bucket) {
  if (bucket == 0u) {
    return std::string(src_key);
  }
  std::string out(src_key);
  out.append("#b");
  out.append(std::to_string(bucket));
  return out;
}

uint16_t requested_bucket(CGSize target_px, ImageResizeMode mode) noexcept {
  if (mode == ImageResizeMode::Center || target_px.width <= 0.0 || target_px.height <= 0.0) {
    return 0u;
  }
  const double edge = std::max(target_px.width, target_px.height);
  if (!std::isfinite(edge) || edge <= 0.0) {
    return 0u;
  }
  return quantize_image_bucket(static_cast<uint32_t>(std::ceil(edge)));
}

}  // namespace

uint16_t quantize_image_bucket(uint32_t px) noexcept {
  if (px == 0u) {
    return 0u;
  }
  for (uint16_t b : kImageDecodeBuckets) {
    if (px <= static_cast<uint32_t>(b)) {
      return b;
    }
  }
  return 0u;
}

NvePlatformImage * _Nullable decode_image_data(NSData * _Nullable data) {
  return decode_image_data_scaled(data, CGSizeZero, ImageResizeMode::Center, nullptr, nullptr, nullptr);
}

NvePlatformImage * _Nullable decode_image_data_scaled(
    NSData * _Nullable data,
    CGSize target_size_px,
    ImageResizeMode mode,
    size_t * _Nullable out_bytes,
    uint16_t * _Nullable out_bucket,
    bool * _Nullable out_is_natural) {
  DecodedAppleImage res = decode_data_scaled_internal(data, target_size_px, mode);
  if (out_bytes != nullptr) *out_bytes = res.bytes;
  if (out_bucket != nullptr) *out_bucket = res.bucket;
  if (out_is_natural != nullptr) *out_is_natural = res.is_natural;
  return res.image;
}

ImageResizeMode parse_image_resize_mode(std::string_view raw) noexcept {
  if (raw.empty()) {
    return ImageResizeMode::Cover;
  }
  const std::string lower = ascii_lower(raw);
  if (lower == "contain") {
    return ImageResizeMode::Contain;
  }
  if (lower == "stretch") {
    return ImageResizeMode::Stretch;
  }
  if (lower == "center") {
    return ImageResizeMode::Center;
  }
  if (lower == "scale-down" || lower == "scaledown") {
    return ImageResizeMode::ScaleDown;
  }
  return ImageResizeMode::Cover;
}

void apply_image_resize_mode(
    NvePlatformImageView * _Nullable image_view,
    ImageResizeMode mode,
    float border_radius) {
  if (image_view == nil) {
    return;
  }
  const BOOL hasRadius = border_radius > 0.0f;
#if TARGET_OS_OSX
  image_view.wantsLayer = YES;
  image_view.imageAlignment = NSImageAlignCenter;
  switch (mode) {
    case ImageResizeMode::Cover:
      image_view.imageScaling = NSImageScaleProportionallyUpOrDown;
      image_view.layer.contentsGravity = kCAGravityResizeAspectFill;
      image_view.layer.masksToBounds = YES;
      break;
    case ImageResizeMode::Contain:
      image_view.imageScaling = NSImageScaleProportionallyUpOrDown;
      image_view.layer.contentsGravity = kCAGravityResizeAspect;
      image_view.layer.masksToBounds = hasRadius;
      break;
    case ImageResizeMode::Stretch:
      image_view.imageScaling = NSImageScaleAxesIndependently;
      image_view.layer.contentsGravity = kCAGravityResize;
      image_view.layer.masksToBounds = hasRadius;
      break;
    case ImageResizeMode::ScaleDown:
      image_view.imageScaling = NSImageScaleProportionallyDown;
      image_view.layer.contentsGravity = kCAGravityCenter;
      image_view.layer.masksToBounds = YES;
      break;
    case ImageResizeMode::Center:
      image_view.imageScaling = NSImageScaleNone;
      image_view.layer.contentsGravity = kCAGravityCenter;
      image_view.layer.masksToBounds = YES;
      break;
  }
#else
  switch (mode) {
    case ImageResizeMode::Cover:
      image_view.contentMode = UIViewContentModeScaleAspectFill;
      image_view.clipsToBounds = YES;
      break;
    case ImageResizeMode::Contain:
      image_view.contentMode = UIViewContentModeScaleAspectFit;
      image_view.clipsToBounds = hasRadius;
      break;
    case ImageResizeMode::Stretch:
      image_view.contentMode = UIViewContentModeScaleToFill;
      image_view.clipsToBounds = hasRadius;
      break;
    case ImageResizeMode::Center:
      image_view.contentMode = UIViewContentModeCenter;
      image_view.clipsToBounds = YES;
      break;
    case ImageResizeMode::ScaleDown: {
      const CGSize img = image_view.image.size;
      const CGSize box = image_view.bounds.size;
      image_view.contentMode = (img.width > box.width || img.height > box.height) ? UIViewContentModeScaleAspectFit
                                                                                 : UIViewContentModeCenter;
      image_view.clipsToBounds = YES;
      break;
    }
  }
#endif
}

struct AppleImageCache::Impl {
  using Callback = void (^)(NvePlatformImage * _Nullable);

  struct Entry {
    std::string key;
    std::string src_key;
    uint16_t bucket = 0u;
    size_t bytes = 0u;
    bool oversized = false;
    NvePlatformImage *image = nil;
  };
  using ListType = std::list<Entry>;
  using MapType = std::unordered_map<std::string, ListType::iterator>;

  Impl(size_t max_entries, size_t max_bytes_budget)
      : capacity(std::max<size_t>(1u, max_entries)),
        max_bytes(std::max<size_t>(1u, max_bytes_budget)),
        decode_queue(dispatch_queue_create("dev.nve.apple.image-decode", DISPATCH_QUEUE_CONCURRENT)),
        worker_sem(dispatch_semaphore_create(kMaxConcurrentDecoders)),
        drain_group(dispatch_group_create()) {}

  mutable std::mutex mu;
  size_t capacity;
  size_t max_bytes;
  size_t total_bytes = 0u;
  uint64_t generation = 1u;
  size_t pending_jobs = 0u;
  bool destroyed = false;
  ListType lru;
  MapType index;
  std::unordered_map<std::string, std::unordered_set<uint16_t>> by_src;
  std::unordered_map<std::string, std::vector<Callback>> in_flight;
  dispatch_queue_t decode_queue;
  dispatch_semaphore_t worker_sem;
  dispatch_group_t drain_group;

  void erase_entry_locked(ListType::iterator it) {
    total_bytes = it->bytes <= total_bytes ? (total_bytes - it->bytes) : 0u;
    auto b_it = by_src.find(it->src_key);
    if (b_it != by_src.end()) {
      b_it->second.erase(it->bucket);
      if (b_it->second.empty()) {
        by_src.erase(b_it);
      }
    }
    index.erase(it->key);
    lru.erase(it);
  }

  void insert_locked(const std::string &src_key, const DecodedAppleImage &decoded) {
    if (decoded.image == nil || decoded.bytes > max_bytes) {
      return;
    }
    const uint16_t eff_bucket = decoded.is_natural ? 0u : decoded.bucket;
    std::string key = make_cache_key(src_key, eff_bucket);
    if (auto existing = index.find(key); existing != index.end()) {
      erase_entry_locked(existing->second);
    }
    while (!lru.empty() && (lru.size() >= capacity || total_bytes + decoded.bytes > max_bytes)) {
      erase_entry_locked(std::prev(lru.end()));
    }
    lru.push_front(Entry{key, src_key, eff_bucket, decoded.bytes, false, decoded.image});
    index.emplace(std::move(key), lru.begin());
    by_src[src_key].insert(eff_bucket);
    total_bytes += decoded.bytes;
  }

  NvePlatformImage * _Nullable touch_locked(const std::string &src_key, uint16_t bucket, bool mark_oversized = false) {
    const std::string key = make_cache_key(src_key, bucket);
    auto it = index.find(key);
    if (it == index.end()) {
      return nil;
    }
    it->second->oversized = mark_oversized;
    lru.splice(lru.begin(), lru, it->second);
    return it->second->image;
  }

  struct BestLookup {
    NvePlatformImage *hit = nil;
    NvePlatformImage *placeholder = nil;
    uint64_t gen = 1u;
  };

  BestLookup lookup_best_locked(const std::string &src_key, uint16_t needed_bucket) {
    BestLookup res{};
    res.gen = generation;
    auto b_it = by_src.find(src_key);
    if (b_it == by_src.end() || b_it->second.empty()) {
      return res;
    }
    const auto &buckets = b_it->second;
    if (buckets.count(0u) != 0u) {
      res.hit = touch_locked(src_key, 0u);
      return res;
    }
    if (needed_bucket == 0u) {
      uint16_t max_b = 0u;
      for (uint16_t b : buckets) max_b = std::max(max_b, b);
      res.placeholder = touch_locked(src_key, max_b);
      return res;
    }
    if (buckets.count(needed_bucket) != 0u) {
      res.hit = touch_locked(src_key, needed_bucket);
      return res;
    }
    const uint32_t max_hyst = static_cast<uint32_t>(needed_bucket) * 2u;
    uint16_t best_hyst = 0u;
    uint16_t best_over = 0u;
    uint16_t best_ph = 0u;
    for (uint16_t b : buckets) {
      if (b == 0u) continue;
      if (b >= needed_bucket && static_cast<uint32_t>(b) <= max_hyst) {
        best_hyst = (best_hyst == 0u) ? b : std::min(best_hyst, b);
      } else if (static_cast<uint32_t>(b) > max_hyst) {
        best_over = (best_over == 0u) ? b : std::min(best_over, b);
      } else {
        best_ph = std::max(best_ph, b);
      }
    }
    if (best_hyst != 0u) {
      res.hit = touch_locked(src_key, best_hyst, false);
      return res;
    }
    if (best_over != 0u) {
      res.hit = touch_locked(src_key, best_over, true);
      return res;
    }
    if (best_ph != 0u) {
      res.placeholder = touch_locked(src_key, best_ph, false);
    }
    return res;
  }

  void trim_to_bytes_locked(size_t target_bytes) {
    // Pass 1: evict oversized buckets from LRU tail first.
    for (auto it = lru.end(); total_bytes > target_bytes && it != lru.begin();) {
      --it;
      if (it->oversized) {
        auto victim = it++;
        erase_entry_locked(victim);
      }
    }
    // Pass 2: normal LRU tail eviction.
    while (total_bytes > target_bytes && !lru.empty()) {
      erase_entry_locked(std::prev(lru.end()));
    }
  }
};

AppleImageCache::AppleImageCache(size_t max_entries, size_t max_bytes)
    : impl_(new Impl(max_entries, max_bytes)) {}

AppleImageCache::~AppleImageCache() {
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    impl_->destroyed = true;
    impl_->generation += 1u;
    impl_->in_flight.clear();
  }
  dispatch_group_wait(impl_->drain_group, DISPATCH_TIME_FOREVER);
  delete impl_;
}

NvePlatformImage * _Nullable AppleImageCache::image_for_source(std::string_view src) {
  return lookup_or_load_source(src, CGSizeZero, ImageResizeMode::Center, false, nil);
}

NvePlatformImage * _Nullable AppleImageCache::lookup_or_load_source(
    std::string_view src,
    CGSize target_size_px,
    ImageResizeMode mode,
    bool async_allowed,
    void (^ _Nullable on_ready)(NvePlatformImage * _Nullable image)) {
  if (src.empty()) {
    return nil;
  }
  std::string src_key(src);
  const uint16_t needed = requested_bucket(target_size_px, mode);
  uint64_t expected_gen = 1u;
  NvePlatformImage *placeholder = nil;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    const Impl::BestLookup found = impl_->lookup_best_locked(src_key, needed);
    if (found.hit != nil) {
      return found.hit;
    }
    placeholder = found.placeholder;
    expected_gen = found.gen;
  }

  const bool is_tiny_inline =
      !starts_with_icase(src, "file://") && src.size() <= kSyncInlineDecodeMaxBytes;
  if (!async_allowed || is_tiny_inline || on_ready == nil) {
    DecodedAppleImage decoded = decode_source_scaled_internal(src, target_size_px, mode);
    if (decoded.image == nil) {
      return placeholder;
    }
    std::lock_guard<std::mutex> lock(impl_->mu);
    if (impl_->generation == expected_gen) {
      impl_->insert_locked(src_key, decoded);
    }
    return decoded.image;
  }

  const std::string inflight_key = make_cache_key(src_key, needed);
  bool should_dispatch = false;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    if (impl_->destroyed) {
      return placeholder;
    }
    auto it = impl_->in_flight.find(inflight_key);
    if (it != impl_->in_flight.end()) {
      it->second.push_back([on_ready copy]);
      return placeholder;
    }
    if (impl_->pending_jobs >= kMaxPendingDecodeJobs) {
      return placeholder;
    }
    impl_->in_flight[inflight_key].push_back([on_ready copy]);
    impl_->pending_jobs += 1u;
    should_dispatch = true;
  }

  if (should_dispatch) {
    Impl *impl = impl_;
    dispatch_group_enter(impl->drain_group);
    dispatch_async(impl->decode_queue, ^{
      dispatch_semaphore_wait(impl->worker_sem, DISPATCH_TIME_FOREVER);
      bool still_current = false;
      {
        std::lock_guard<std::mutex> lock(impl->mu);
        still_current = !impl->destroyed && impl->generation == expected_gen;
      }
      DecodedAppleImage decoded{};
      if (still_current) {
        decoded = decode_source_scaled_internal(src_key, target_size_px, mode);
      }
      std::vector<Impl::Callback> callbacks;
      bool committed = false;
      {
        std::lock_guard<std::mutex> lock(impl->mu);
        if (auto it = impl->in_flight.find(inflight_key); it != impl->in_flight.end()) {
          callbacks = std::move(it->second);
          impl->in_flight.erase(it);
        }
        if (impl->pending_jobs > 0u) {
          impl->pending_jobs -= 1u;
        }
        if (!impl->destroyed && impl->generation == expected_gen && decoded.image != nil) {
          impl->insert_locked(src_key, decoded);
          committed = true;
        }
      }
      dispatch_semaphore_signal(impl->worker_sem);
      if (committed && !callbacks.empty()) {
        NvePlatformImage *ready_img = decoded.image;
        dispatch_async(dispatch_get_main_queue(), ^{
          for (Impl::Callback cb : callbacks) {
            if (cb != nil) cb(ready_img);
          }
        });
      }
      dispatch_group_leave(impl->drain_group);
    });
  }
  return placeholder;
}

NvePlatformImage * _Nullable AppleImageCache::lookup_or_load_encoded(
    std::string_view key,
    NSData * _Nullable data,
    CGSize target_size_px,
    ImageResizeMode mode,
    bool async_allowed,
    void (^ _Nullable on_ready)(NvePlatformImage * _Nullable image)) {
  if (key.empty() || data == nil || data.length == 0u) {
    return nil;
  }
  std::string src_key(key);
  const uint16_t needed = requested_bucket(target_size_px, mode);
  uint64_t expected_gen = 1u;
  NvePlatformImage *placeholder = nil;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    const Impl::BestLookup found = impl_->lookup_best_locked(src_key, needed);
    if (found.hit != nil) {
      return found.hit;
    }
    placeholder = found.placeholder;
    expected_gen = found.gen;
  }

  const bool is_tiny = data.length <= kSyncInlineDecodeMaxBytes;
  if (!async_allowed || is_tiny || on_ready == nil) {
    DecodedAppleImage decoded = decode_data_scaled_internal(data, target_size_px, mode);
    if (decoded.image == nil) {
      return placeholder;
    }
    std::lock_guard<std::mutex> lock(impl_->mu);
    if (impl_->generation == expected_gen) {
      impl_->insert_locked(src_key, decoded);
    }
    return decoded.image;
  }

  NSData *data_copy = [data copy];
  const std::string inflight_key = make_cache_key(src_key, needed);
  bool should_dispatch = false;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    if (impl_->destroyed) {
      return placeholder;
    }
    auto it = impl_->in_flight.find(inflight_key);
    if (it != impl_->in_flight.end()) {
      it->second.push_back([on_ready copy]);
      return placeholder;
    }
    if (impl_->pending_jobs >= kMaxPendingDecodeJobs) {
      return placeholder;
    }
    impl_->in_flight[inflight_key].push_back([on_ready copy]);
    impl_->pending_jobs += 1u;
    should_dispatch = true;
  }

  if (should_dispatch) {
    Impl *impl = impl_;
    dispatch_group_enter(impl->drain_group);
    dispatch_async(impl->decode_queue, ^{
      dispatch_semaphore_wait(impl->worker_sem, DISPATCH_TIME_FOREVER);
      bool still_current = false;
      {
        std::lock_guard<std::mutex> lock(impl->mu);
        still_current = !impl->destroyed && impl->generation == expected_gen;
      }
      DecodedAppleImage decoded{};
      if (still_current) {
        decoded = decode_data_scaled_internal(data_copy, target_size_px, mode);
      }
      std::vector<Impl::Callback> callbacks;
      bool committed = false;
      {
        std::lock_guard<std::mutex> lock(impl->mu);
        if (auto it = impl->in_flight.find(inflight_key); it != impl->in_flight.end()) {
          callbacks = std::move(it->second);
          impl->in_flight.erase(it);
        }
        if (impl->pending_jobs > 0u) {
          impl->pending_jobs -= 1u;
        }
        if (!impl->destroyed && impl->generation == expected_gen && decoded.image != nil) {
          impl->insert_locked(src_key, decoded);
          committed = true;
        }
      }
      dispatch_semaphore_signal(impl->worker_sem);
      if (committed && !callbacks.empty()) {
        NvePlatformImage *ready_img = decoded.image;
        dispatch_async(dispatch_get_main_queue(), ^{
          for (Impl::Callback cb : callbacks) {
            if (cb != nil) cb(ready_img);
          }
        });
      }
      dispatch_group_leave(impl->drain_group);
    });
  }
  return placeholder;
}

void AppleImageCache::trim_memory(MemoryPressureLevel level) noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  switch (level) {
    case MemoryPressureLevel::Moderate:
      impl_->trim_to_bytes_locked(impl_->max_bytes / 2u);
      break;
    case MemoryPressureLevel::Background:
#if TARGET_OS_OSX
      impl_->trim_to_bytes_locked(impl_->max_bytes / 4u);
#else
      impl_->trim_to_bytes_locked(0u);
#endif
      break;
    case MemoryPressureLevel::Critical:
      impl_->generation += 1u;
      impl_->index.clear();
      impl_->by_src.clear();
      impl_->lru.clear();
      impl_->total_bytes = 0u;
      impl_->in_flight.clear();
      break;
  }
}

void AppleImageCache::clear() noexcept {
  trim_memory(MemoryPressureLevel::Critical);
}

void AppleImageCache::drain() noexcept {
  dispatch_group_wait(impl_->drain_group, DISPATCH_TIME_FOREVER);
}

size_t AppleImageCache::size() const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->lru.size();
}

size_t AppleImageCache::total_bytes() const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->total_bytes;
}

size_t AppleImageCache::capacity() const noexcept {
  return impl_->capacity;
}

size_t AppleImageCache::max_bytes() const noexcept {
  return impl_->max_bytes;
}

uint64_t AppleImageCache::generation() const noexcept {
  std::lock_guard<std::mutex> lock(impl_->mu);
  return impl_->generation;
}

AppleImageCache &shared_image_cache() {
  static AppleImageCache *kShared = new AppleImageCache(128u, kDefaultAppleImageCacheBytes);
  return *kShared;
}

} // namespace nve::apple
