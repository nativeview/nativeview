#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

#import "NveAppleImageCache.h"

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <filesystem>
#include <functional>
#include <memory>
#include <string>
#include <thread>
#include <vector>

namespace {

int gFailures = 0;

#define CHECK(cond)                                                                         \
  do {                                                                                      \
    if (!(cond)) {                                                                          \
      std::fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond);                  \
      ++gFailures;                                                                          \
    }                                                                                       \
  } while (false)

NSData *make_test_png(size_t width, size_t height, uint8_t r, uint8_t g, uint8_t b) {
  std::vector<uint8_t> pixels(width * height * 4u);
  for (size_t y = 0; y < height; ++y) {
    for (size_t x = 0; x < width; ++x) {
      const size_t idx = (y * width + x) * 4u;
      pixels[idx] = static_cast<uint8_t>(r + (x & 0x3Fu));
      pixels[idx + 1u] = static_cast<uint8_t>(g + (y & 0x3Fu));
      pixels[idx + 2u] = b;
      pixels[idx + 3u] = 255u;
    }
  }
  CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
  CGDataProviderRef provider =
      CGDataProviderCreateWithData(nullptr, pixels.data(), pixels.size(), nullptr);
  CGImageRef cg = CGImageCreate(
      width, height, 8, 32, width * 4u, cs,
      static_cast<CGBitmapInfo>(
          static_cast<uint32_t>(kCGBitmapByteOrder32Big) |
          static_cast<uint32_t>(kCGImageAlphaLast)),
      provider, nullptr, false, kCGRenderingIntentDefault);
  NSMutableData *out = [NSMutableData data];
  CGImageDestinationRef dest = CGImageDestinationCreateWithData(
      (__bridge CFMutableDataRef)out, (__bridge CFStringRef)UTTypePNG.identifier, 1, nullptr);
  CGImageDestinationAddImage(dest, cg, nullptr);
  CGImageDestinationFinalize(dest);
  CFRelease(dest);
  CGImageRelease(cg);
  CGDataProviderRelease(provider);
  CGColorSpaceRelease(cs);
  return out;
}

NSData *make_oriented_jpeg(size_t width, size_t height, int orientation) {
  CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
  CGContextRef ctx = CGBitmapContextCreate(nullptr, width, height, 8, 0, cs,
                                           static_cast<uint32_t>(kCGImageAlphaPremultipliedLast));
  CGContextSetRGBFillColor(ctx, 0.2, 0.5, 0.8, 1.0);
  CGContextFillRect(ctx, CGRectMake(0, 0, width, height));
  CGImageRef cg = CGBitmapContextCreateImage(ctx);
  NSMutableData *out = [NSMutableData data];
  CGImageDestinationRef dest = CGImageDestinationCreateWithData(
      (__bridge CFMutableDataRef)out, (__bridge CFStringRef)UTTypeJPEG.identifier, 1, nullptr);
  NSDictionary *props = @{(__bridge NSString *)kCGImagePropertyOrientation : @(orientation)};
  CGImageDestinationAddImage(dest, cg, (__bridge CFDictionaryRef)props);
  CGImageDestinationFinalize(dest);
  CFRelease(dest);
  CGImageRelease(cg);
  CGContextRelease(ctx);
  CGColorSpaceRelease(cs);
  return out;
}

/// Drains `cache` and spins the main run loop so queued `on_ready` callbacks are delivered.
void settle(nve::apple::AppleImageCache &cache) {
  cache.drain();
  for (int i = 0; i < 10; ++i) {
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
  }
}

std::string write_temp_png(NSData *png, const char *tag) {
  const std::filesystem::path p = std::filesystem::temp_directory_path() /
                                  (std::string("nve_apple_img_") + tag + "_" + std::to_string(getpid()) + ".png");
  [png writeToFile:@(p.c_str()) atomically:YES];
  return "file://" + p.string();
}

/// Blocks every decode until `open()` (then passes through), so purges and full queues land
/// deterministically while decodes are in flight.
struct DecodeGate {
  dispatch_semaphore_t sem = dispatch_semaphore_create(0);
  std::function<void()> hook() const {
    dispatch_semaphore_t s = sem;
    return [s] {
      dispatch_semaphore_wait(s, DISPATCH_TIME_FOREVER);
      dispatch_semaphore_signal(s);
    };
  }
  void open() const { dispatch_semaphore_signal(sem); }
};

size_t max_backing_pixel_edge(NSImage *img) {
  if (img == nil) return 0u;
  CGImageRef cg = [img CGImageForProposedRect:nullptr context:nil hints:nil];
  if (cg == nullptr) return 0u;
  return std::max(CGImageGetWidth(cg), CGImageGetHeight(cg));
}

}  // namespace

int main() {
  @autoreleasepool {
    // 1. Thumbnail downscale caps decoded CGImage pixels to quantized bucket while preserving natural NSImage.size.
    {
      NSData *largePng = make_test_png(1024, 768, 40, 120, 200);
      size_t bytes = 0u;
      uint16_t bucket = 0u;
      bool isNatural = true;
      NSImage *thumb = nve::apple::decode_image_data_scaled(
          largePng, CGSizeMake(100, 75), nve::apple::ImageResizeMode::Contain,
          &bytes, &bucket, &isNatural);
      CHECK(thumb != nil);
      CHECK(!isNatural);
      CHECK(bucket == 128u);
      CHECK(max_backing_pixel_edge(thumb) <= 128u);
      // Preserves exact natural point size so ScaleDown/Center never shrink.
      CHECK(std::abs(thumb.size.width - 1024.0) < 0.5);
      CHECK(std::abs(thumb.size.height - 768.0) < 0.5);
      CHECK(bytes > 0u && bytes <= 128u * 128u * 4u + 4096u);
    }

    // 2. Small icons (<= 256px) skip downscaling completely.
    {
      NSData *iconPng = make_test_png(128, 128, 220, 60, 80);
      uint16_t bucket = 999u;
      bool isNatural = false;
      NSImage *icon = nve::apple::decode_image_data_scaled(
          iconPng, CGSizeMake(32, 32), nve::apple::ImageResizeMode::Contain,
          nullptr, &bucket, &isNatural);
      CHECK(icon != nil);
      CHECK(isNatural);
      CHECK(bucket == 0u);
      CHECK(max_backing_pixel_edge(icon) == 128u);
    }

    // 3. Byte-budget LRU eviction & MemoryPressureLevel trimming (Moderate / Background / Critical).
    {
      nve::apple::AppleImageCache cache(32u, 200u * 1024u);
      for (int i = 0; i < 6; ++i) {
        NSData *png = make_test_png(128, 128, static_cast<uint8_t>(i * 40), 100, 150);
        const std::string key = "enc-" + std::to_string(i);
        NSImage *img = cache.lookup_or_load_encoded(
            key, png, CGSizeMake(128, 128), nve::apple::ImageResizeMode::Contain, false, nil);
        CHECK(img != nil);
      }
      CHECK(cache.total_bytes() <= 200u * 1024u);
      CHECK(cache.size() > 0u);

      cache.trim_memory(nve::apple::MemoryPressureLevel::Moderate);
      CHECK(cache.total_bytes() <= 100u * 1024u);

      cache.trim_memory(nve::apple::MemoryPressureLevel::Background);
      CHECK(cache.total_bytes() <= 50u * 1024u);

      const uint64_t genBefore = cache.generation();
      cache.trim_memory(nve::apple::MemoryPressureLevel::Critical);
      CHECK(cache.size() == 0u);
      CHECK(cache.total_bytes() == 0u);
      CHECK(cache.generation() > genBefore);
    }

    // 4. Thread-safe concurrent access & async off-main file:// thumbnail load + generation fence.
    {
      const std::filesystem::path tmpFile =
          std::filesystem::temp_directory_path() / "nve_apple_img_cache_test.png";
      NSData *largePng = make_test_png(1024, 768, 10, 180, 90);
      CHECK([largePng writeToFile:@(tmpFile.c_str()) atomically:YES]);
      const std::string fileUri = "file://" + tmpFile.string();

      nve::apple::AppleImageCache cache(16u, 16u * 1024u * 1024u);
      auto readyCount = std::make_shared<std::atomic<int>>(0);
      NSImage *initial = cache.lookup_or_load_source(
          fileUri, CGSizeMake(120, 90), nve::apple::ImageResizeMode::Contain, true,
          ^(NvePlatformImage *img) {
            if (img != nil && max_backing_pixel_edge(img) <= 128u) {
              readyCount->fetch_add(1);
            }
          });
      CHECK(initial == nil);
      cache.drain();
      for (int i = 0; i < 50 && readyCount->load() == 0; ++i) {
        [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
      }
      CHECK(readyCount->load() == 1);
      CHECK(cache.size() == 1u);

      // Multithreaded concurrent reads + trims must never race or crash.
      std::vector<std::thread> threads;
      for (int t = 0; t < 4; ++t) {
        threads.emplace_back([&cache, &fileUri, t]() {
          @autoreleasepool {
            for (int iter = 0; iter < 25; ++iter) {
              (void)cache.lookup_or_load_source(
                  fileUri, CGSizeMake(120, 90), nve::apple::ImageResizeMode::Contain, false, nil);
              if (t == 0 && (iter % 5) == 0) {
                cache.trim_memory(nve::apple::MemoryPressureLevel::Moderate);
              }
            }
          }
        });
      }
      for (auto &th : threads) th.join();
      cache.drain();

      std::error_code ec;
      std::filesystem::remove(tmpFile, ec);
    }

    // 5. Aspect-mismatched `.contain` (1600x900 in a 200x400 box decodes bucket 256 while the
    //    box max edge is 512): dimension-aware lookups hit after one decode, never re-decode.
    {
      const std::string uri = write_temp_png(make_test_png(1600, 900, 30, 60, 90), "aspect");
      nve::apple::AppleImageCache cache(16u, 64u * 1024u * 1024u);
      auto ready = std::make_shared<std::atomic<int>>(0);
      for (int i = 0; i < 5; ++i) {
        NSImage *img = cache.lookup_or_load_source(uri, CGSizeMake(200, 400), nve::apple::ImageResizeMode::Contain,
                                                   true, ^(NvePlatformImage *) { ready->fetch_add(1); });
        CHECK((i == 0) == (img == nil));
        if (img != nil) CHECK(max_backing_pixel_edge(img) <= 256u);
        settle(cache);
      }
      CHECK(ready->load() == 1);
      CHECK(cache.size() == 1u);
    }

    // 6. Over-budget decodes are still delivered to retained views (residency is optional).
    {
      const std::string uri = write_temp_png(make_test_png(1024, 768, 1, 2, 3), "budget");
      nve::apple::AppleImageCache cache(8u, 16u * 1024u);
      auto images = std::make_shared<std::atomic<int>>(0);
      auto calls = std::make_shared<std::atomic<int>>(0);
      (void)cache.lookup_or_load_source(uri, CGSizeMake(512, 384), nve::apple::ImageResizeMode::Contain, true,
                                        ^(NvePlatformImage *img) {
                                          calls->fetch_add(1);
                                          if (img != nil) images->fetch_add(1);
                                        });
      settle(cache);
      CHECK(calls->load() == 1 && images->load() == 1);
      CHECK(cache.size() == 0u);
    }

    // 7. A `Critical` purge landing mid-decode answers the fenced waiter with "request again" (nil)
    //    and never swallows the post-purge request for the same key.
    {
      const std::string uri = write_temp_png(make_test_png(2048, 1536, 9, 9, 9), "gen");
      DecodeGate gate;
      nve::apple::AppleImageCache cache(16u, 64u * 1024u * 1024u, gate.hook());
      auto first = std::make_shared<std::vector<bool>>();
      auto second = std::make_shared<std::vector<bool>>();
      const CGSize target = CGSizeMake(300, 225);
      (void)cache.lookup_or_load_source(uri, target, nve::apple::ImageResizeMode::Contain, true,
                                        ^(NvePlatformImage *img) { first->push_back(img != nil); });
      cache.trim_memory(nve::apple::MemoryPressureLevel::Critical);
      (void)cache.lookup_or_load_source(uri, target, nve::apple::ImageResizeMode::Contain, true,
                                        ^(NvePlatformImage *img) { second->push_back(img != nil); });
      gate.open();
      settle(cache);
      CHECK(*first == std::vector<bool>{false});
      CHECK(*second == std::vector<bool>{true});
      CHECK(cache.size() == 1u);
    }

    // 7a. A live parked request is never stranded behind parked requests that do not re-queue.
    {
      DecodeGate gate;
      nve::apple::AppleImageCache cache(16u, 256u * 1024u * 1024u, gate.hook());
      auto noop = ^(NvePlatformImage *) {};
      for (int i = 0; i < 80; ++i) {  // more than the queue cap + running pumps: the queue is full
        const std::string uri = write_temp_png(make_test_png(300, 200, 1, static_cast<uint8_t>(i), 1),
                                               ("fill" + std::to_string(i)).c_str());
        (void)cache.lookup_or_load_source(uri, CGSizeMake(150, 100), nve::apple::ImageResizeMode::Contain, true, noop);
      }
      const std::string live = write_temp_png(make_test_png(300, 200, 9, 1, 9), "live");
      auto loaded = std::make_shared<bool>(false);
      nve::apple::AppleImageCache *cache_ptr = &cache;
      std::function<void()> request;
      std::function<void()> *request_ptr = &request;
      request = [cache_ptr, request_ptr, live, loaded] {
        NvePlatformImage *img = cache_ptr->lookup_or_load_source(
            live, CGSizeMake(150, 100), nve::apple::ImageResizeMode::Contain, true, ^(NvePlatformImage *ready) {
              if (ready != nil) {
                *loaded = true;
              } else {
                (*request_ptr)();  // "request again"
              }
            });
        if (img != nil) *loaded = true;
      };
      request();  // parked first...
      for (int i = 0; i < 80; ++i) {  // ...then dead requests (they never re-request) above it
        const std::string uri = write_temp_png(make_test_png(300, 200, 2, static_cast<uint8_t>(i), 2),
                                               ("dead" + std::to_string(i)).c_str());
        (void)cache.lookup_or_load_source(uri, CGSizeMake(150, 100), nve::apple::ImageResizeMode::Contain, true, noop);
      }
      gate.open();
      for (int round = 0; round < 300 && !*loaded; ++round) settle(cache);
      CHECK(*loaded);
    }

    // 7f. A request whose encoded cache is gone re-issues nothing (weak, never dangling).
    {
      auto owner = std::make_shared<nve::apple::AppleImageCache>(8u, 1u << 20);
      auto request = std::make_shared<nve::apple::ImageRequest>();
      request->encoded = make_test_png(512, 512, 4, 4, 4);
      request->encoded_key = "enc";
      request->encoded_cache = owner;
      request->target_px = CGSizeMake(64, 64);
      owner.reset();
      CHECK(nve::apple::issue_image_request(request, ^BOOL(NvePlatformImage *) { return YES; }) == nil);
    }

    // 7b. `issue_image_request` re-issues on "request again": more requests than the queue cap,
    //     purged mid-flight, all still end up delivered.
    {
      nve::apple::shared_image_cache().clear();
      std::vector<std::string> uris;
      for (int i = 0; i < 80; ++i) {
        uris.push_back(write_temp_png(make_test_png(600, 400, static_cast<uint8_t>(i), 1, 1),
                                      ("cap" + std::to_string(i)).c_str()));
      }
      auto delivered = std::make_shared<std::vector<int>>(uris.size(), 0);
      for (size_t i = 0; i < uris.size(); ++i) {
        auto request = std::make_shared<nve::apple::ImageRequest>();
        request->url = uris[i];
        request->target_px = CGSizeMake(300, 200);
        request->fit = nve::apple::ImageResizeMode::Contain;
        NvePlatformImage *immediate = nve::apple::issue_image_request(request, ^BOOL(NvePlatformImage *img) {
          if (img != nil) (*delivered)[i] = 1;
          return YES;
        });
        if (immediate != nil) (*delivered)[i] = 1;
        if (i == 40) nve::apple::trim_all_image_caches(nve::apple::MemoryPressureLevel::Critical);
      }
      for (int round = 0; round < 200 && std::count(delivered->begin(), delivered->end(), 1) < 80; ++round) {
        settle(nve::apple::shared_image_cache());
      }
      CHECK(std::count(delivered->begin(), delivered->end(), 1) == 80);
    }

    // 7c. OS pressure reaches every live cache (shared + per-reconciler), not just the shared one.
    {
      const std::string uri = write_temp_png(make_test_png(64, 64, 3, 3, 3), "registry");
      const size_t before = nve::apple::live_image_cache_count();
      auto a = std::make_unique<nve::apple::AppleImageCache>(8u, 1u << 20);
      nve::apple::AppleImageCache b(8u, 1u << 20);
      CHECK(nve::apple::live_image_cache_count() == before + 2u);
      (void)a->image_for_source(uri);
      (void)b.image_for_source(uri);
      CHECK(a->size() == 1u && b.size() == 1u);
      nve::apple::trim_all_image_caches(nve::apple::MemoryPressureLevel::Critical);
      CHECK(a->size() == 0u && b.size() == 0u);
      a.reset();
      CHECK(nve::apple::live_image_cache_count() == before + 1u);
    }

    // 7d. Requests before natural dimensions are known share one decode, and an oversized bucket
    //     is drawn as a placeholder while the right size decodes.
    {
      const std::string uri = write_temp_png(make_test_png(2000, 1500, 7, 7, 7), "dims");
      nve::apple::AppleImageCache cache(16u, 64u * 1024u * 1024u);
      auto calls = std::make_shared<std::atomic<int>>(0);
      void (^count)(NvePlatformImage *) = ^(NvePlatformImage *) { calls->fetch_add(1); };
      (void)cache.lookup_or_load_source(uri, CGSizeMake(200, 400), nve::apple::ImageResizeMode::Contain, true, count);
      (void)cache.lookup_or_load_source(uri, CGSizeMake(600, 300), nve::apple::ImageResizeMode::Contain, true, count);
      settle(cache);
      CHECK(calls->load() == 2);
      CHECK(cache.size() == 1u);
      (void)cache.lookup_or_load_source(uri, CGSizeMake(1024, 768), nve::apple::ImageResizeMode::Contain, true, count);
      settle(cache);
      CHECK(cache.size() == 2u);  // the 1024 bucket decoded alongside the first one
      NSImage *ph = cache.lookup_or_load_source(uri, CGSizeMake(64, 48), nve::apple::ImageResizeMode::Contain, true, count);
      CHECK(ph != nil && max_backing_pixel_edge(ph) > 128u);  // oversized served as placeholder...
      settle(cache);
      NSImage *right = cache.lookup_or_load_source(uri, CGSizeMake(64, 48), nve::apple::ImageResizeMode::Contain, true, count);
      CHECK(right != nil && max_backing_pixel_edge(right) <= 64u);  // ...then the right size
    }

    // 8. Destroying a cache with queued + running decodes neither blocks nor crashes, and its
    //    orphaned pumps finish and free the shared state: the gate (owned by that state) holds a
    //    sentinel whose destruction is awaited. The bound only turns a leak into a failure
    //    instead of a hang; pumps exit within milliseconds of the gate opening.
    {
      const std::string uri = write_temp_png(make_test_png(1024, 1024, 5, 5, 5), "dealloc");
      for (int round = 0; round < 4; ++round) {
        DecodeGate gate;
        dispatch_semaphore_t freed = dispatch_semaphore_create(0);
        struct Sentinel {
          explicit Sentinel(dispatch_semaphore_t s) : freed(s) {}
          Sentinel(const Sentinel &) = delete;
          ~Sentinel() { dispatch_semaphore_signal(freed); }
          dispatch_semaphore_t freed;
        };
        auto sentinel = std::make_shared<Sentinel>(freed);
        std::function<void()> hold = gate.hook();
        auto cache = std::make_unique<nve::apple::AppleImageCache>(
            8u, 64u * 1024u * 1024u, [hold, sentinel] { hold(); });
        sentinel.reset();
        for (int edge = 300; edge <= 1000; edge += 100) {
          (void)cache->lookup_or_load_source(uri, CGSizeMake(edge + round, edge), nve::apple::ImageResizeMode::Contain,
                                             true, ^(NvePlatformImage *) {});
        }
        cache.reset();  // returns while pumps are still held in the gate
        gate.open();
        CHECK(dispatch_semaphore_wait(freed, dispatch_time(DISPATCH_TIME_NOW, 30 * NSEC_PER_SEC)) == 0);
      }
    }

    // 9. Full-resolution fallback honors EXIF orientation (400x200 tagged 6 displays 200x400).
    {
      NSImage *img = nve::apple::decode_image_data(make_oriented_jpeg(400, 200, 6));
      CHECK(img != nil);
      CHECK(std::lround(img.size.width) == 200 && std::lround(img.size.height) == 400);
      CGImageRef cg = [img CGImageForProposedRect:nullptr context:nil hints:nil];
      CHECK(cg != nullptr && CGImageGetWidth(cg) == 200u && CGImageGetHeight(cg) == 400u);
    }
  }

  if (gFailures > 0) {
    std::fprintf(stderr, "apple_image_cache_test: %d failure(s)\n", gFailures);
    return 1;
  }
  std::printf("apple_image_cache_test: OK\n");
  return 0;
}
