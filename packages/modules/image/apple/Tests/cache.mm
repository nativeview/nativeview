#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

#import <nv/image/apple/cache.h>
#import "nv/image/apple/core.h"

#include <arpa/inet.h>
#include <netinet/in.h>
#include <sys/socket.h>
#include <unistd.h>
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
void settle(nv::image::apple::AppleImageCache &cache) {
  cache.drain();
  for (int i = 0; i < 10; ++i) {
    [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
  }
}

std::string write_temp_png(NSData *png, const char *tag) {
  const std::filesystem::path p = std::filesystem::temp_directory_path() /
                                  (std::string("nv_apple_img_") + tag + "_" + std::to_string(getpid()) + ".png");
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
      NSImage *thumb = nv::image::apple::decode_image_data_scaled(
          largePng, CGSizeMake(100, 75), NV_IMAGE_FIT_CONTAIN,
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

    // One-shot renders must not depend on main-queue timing. Nesting preserves
    // the outer policy. An ordinary cold request afterwards still runs off-thread.
    {
      using namespace nv::image::apple;
      auto cache = std::make_shared<AppleImageCache>();
      NSData *png = make_test_png(1024, 768, 40, 120, 200);
      auto callbacks = std::make_shared<int>(0);
      auto load = [&](const char *key) {
        auto request = std::make_shared<ImageRequest>();
        request->encoded = png;
        request->encoded_key = key;
        request->encoded_cache = cache;
        request->target_px = CGSizeMake(100, 75);
        return issue_image_request(request, ^BOOL(NvPlatformImage *image) {
          if (image != nil) ++*callbacks;
          return NO;
        });
      };
      {
        ScopedEmbeddedImageDecode capture;
        {
          ScopedEmbeddedImageDecode nested;
          auto image = load("nested");
          CHECK(image != nil && max_backing_pixel_edge(image) <= 128u);
        }
        CHECK(load("capture") != nil);
        CHECK(load("nested") != nil);
        CHECK(cache->size() == 2u);
      }
      CHECK(load("live") == nil);
      settle(*cache);
      CHECK(*callbacks == 1);
    }

    // 2. Small icons (<= 256px) skip downscaling completely.
    {
      NSData *iconPng = make_test_png(128, 128, 220, 60, 80);
      uint16_t bucket = 999u;
      bool isNatural = false;
      NSImage *icon = nv::image::apple::decode_image_data_scaled(
          iconPng, CGSizeMake(32, 32), NV_IMAGE_FIT_CONTAIN,
          nullptr, &bucket, &isNatural);
      CHECK(icon != nil);
      CHECK(isNatural);
      CHECK(bucket == 0u);
      CHECK(max_backing_pixel_edge(icon) == 128u);
    }

    // 3. Byte-budget LRU eviction & NvMemoryPressureLevel trimming (Moderate / Background / Critical).
    {
      nv::image::apple::AppleImageCache cache(32u, 200u * 1024u);
      for (int i = 0; i < 6; ++i) {
        NSData *png = make_test_png(128, 128, static_cast<uint8_t>(i * 40), 100, 150);
        const std::string key = "enc-" + std::to_string(i);
        NSImage *img = cache.lookup_or_load_encoded(
            key, png, CGSizeMake(128, 128), NV_IMAGE_FIT_CONTAIN, false, nil);
        CHECK(img != nil);
      }
      CHECK(cache.total_bytes() <= 200u * 1024u);
      CHECK(cache.size() > 0u);

      cache.trim_memory(NV_MEMORY_PRESSURE_MODERATE);
      CHECK(cache.total_bytes() <= 100u * 1024u);

      cache.trim_memory(NV_MEMORY_PRESSURE_BACKGROUND);
      CHECK(cache.total_bytes() <= 50u * 1024u);

      const uint64_t genBefore = cache.generation();
      cache.trim_memory(NV_MEMORY_PRESSURE_CRITICAL);
      CHECK(cache.size() == 0u);
      CHECK(cache.total_bytes() == 0u);
      CHECK(cache.generation() > genBefore);
    }

    // 4. Thread-safe concurrent access & async off-main file:// thumbnail load + generation fence.
    {
      const std::filesystem::path tmpFile =
          std::filesystem::temp_directory_path() / "nv_apple_img_cache_test.png";
      NSData *largePng = make_test_png(1024, 768, 10, 180, 90);
      CHECK([largePng writeToFile:@(tmpFile.c_str()) atomically:YES]);
      const std::string fileUri = "file://" + tmpFile.string();

      nv::image::apple::AppleImageCache cache(16u, 16u * 1024u * 1024u);
      auto readyCount = std::make_shared<std::atomic<int>>(0);
      NSImage *initial = cache.lookup_or_load_source(
          fileUri, CGSizeMake(120, 90), NV_IMAGE_FIT_CONTAIN, true,
          ^(NvPlatformImage *img) {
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
                  fileUri, CGSizeMake(120, 90), NV_IMAGE_FIT_CONTAIN, false, nil);
              if (t == 0 && (iter % 5) == 0) {
                cache.trim_memory(NV_MEMORY_PRESSURE_MODERATE);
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
      nv::image::apple::AppleImageCache cache(16u, 64u * 1024u * 1024u);
      auto ready = std::make_shared<std::atomic<int>>(0);
      for (int i = 0; i < 5; ++i) {
        NSImage *img = cache.lookup_or_load_source(uri, CGSizeMake(200, 400), NV_IMAGE_FIT_CONTAIN,
                                                   true, ^(NvPlatformImage *) { ready->fetch_add(1); });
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
      nv::image::apple::AppleImageCache cache(8u, 16u * 1024u);
      auto images = std::make_shared<std::atomic<int>>(0);
      auto calls = std::make_shared<std::atomic<int>>(0);
      (void)cache.lookup_or_load_source(uri, CGSizeMake(512, 384), NV_IMAGE_FIT_CONTAIN, true,
                                        ^(NvPlatformImage *img) {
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
      nv::image::apple::AppleImageCache cache(16u, 64u * 1024u * 1024u, gate.hook());
      auto first = std::make_shared<std::vector<bool>>();
      auto second = std::make_shared<std::vector<bool>>();
      const CGSize target = CGSizeMake(300, 225);
      (void)cache.lookup_or_load_source(uri, target, NV_IMAGE_FIT_CONTAIN, true,
                                        ^(NvPlatformImage *img) { first->push_back(img != nil); });
      cache.trim_memory(NV_MEMORY_PRESSURE_CRITICAL);
      (void)cache.lookup_or_load_source(uri, target, NV_IMAGE_FIT_CONTAIN, true,
                                        ^(NvPlatformImage *img) { second->push_back(img != nil); });
      gate.open();
      settle(cache);
      CHECK(*first == std::vector<bool>{false});
      CHECK(*second == std::vector<bool>{true});
      CHECK(cache.size() == 1u);
    }

    // 7a. A live parked request is never stranded behind parked requests that do not re-queue.
    {
      DecodeGate gate;
      nv::image::apple::AppleImageCache cache(16u, 256u * 1024u * 1024u, gate.hook());
      auto noop = ^(NvPlatformImage *) {};
      for (int i = 0; i < 80; ++i) {
        const std::string uri = write_temp_png(make_test_png(300, 200, 1, static_cast<uint8_t>(i), 1),
                                               ("fill" + std::to_string(i)).c_str());
        (void)cache.lookup_or_load_source(uri, CGSizeMake(150, 100), NV_IMAGE_FIT_CONTAIN, true, noop);
      }
      const std::string live = write_temp_png(make_test_png(300, 200, 9, 1, 9), "live");
      auto loaded = std::make_shared<bool>(false);
      nv::image::apple::AppleImageCache *cache_ptr = &cache;
      std::function<void()> request;
      std::function<void()> *request_ptr = &request;
      request = [cache_ptr, request_ptr, live, loaded] {
        NvPlatformImage *img = cache_ptr->lookup_or_load_source(
            live, CGSizeMake(150, 100), NV_IMAGE_FIT_CONTAIN, true, ^(NvPlatformImage *ready) {
              if (ready != nil) {
                *loaded = true;
              } else {
                (*request_ptr)();
              }
            });
        if (img != nil) *loaded = true;
      };
      request();
      for (int i = 0; i < 80; ++i) {
        const std::string uri = write_temp_png(make_test_png(300, 200, 2, static_cast<uint8_t>(i), 2),
                                               ("dead" + std::to_string(i)).c_str());
        (void)cache.lookup_or_load_source(uri, CGSizeMake(150, 100), NV_IMAGE_FIT_CONTAIN, true, noop);
      }
      gate.open();
      for (int round = 0; round < 300 && !*loaded; ++round) settle(cache);
      CHECK(*loaded);
    }

    // 7f. A request whose encoded cache is gone re-issues nothing (weak, never dangling).
    {
      auto owner = std::make_shared<nv::image::apple::AppleImageCache>(8u, 1u << 20);
      auto request = std::make_shared<nv::image::apple::ImageRequest>();
      request->encoded = make_test_png(512, 512, 4, 4, 4);
      request->encoded_key = "enc";
      request->encoded_cache = owner;
      request->target_px = CGSizeMake(64, 64);
      owner.reset();
      CHECK(nv::image::apple::issue_image_request(request, ^BOOL(NvPlatformImage *) { return YES; }) == nil);
    }

    // 7b. `issue_image_request` re-issues on "request again": more requests than the queue cap,
    //     purged mid-flight, all still end up delivered.
    {
      nv::image::apple::shared_image_cache().clear();
      std::vector<std::string> uris;
      for (int i = 0; i < 80; ++i) {
        uris.push_back(write_temp_png(make_test_png(600, 400, static_cast<uint8_t>(i), 1, 1),
                                      ("cap" + std::to_string(i)).c_str()));
      }
      auto delivered = std::make_shared<std::vector<int>>(uris.size(), 0);
      for (size_t i = 0; i < uris.size(); ++i) {
        auto request = std::make_shared<nv::image::apple::ImageRequest>();
        request->url = uris[i];
        request->target_px = CGSizeMake(300, 200);
        request->fit = NV_IMAGE_FIT_CONTAIN;
        NvPlatformImage *immediate = nv::image::apple::issue_image_request(request, ^BOOL(NvPlatformImage *img) {
          if (img != nil) (*delivered)[i] = 1;
          return YES;
        });
        if (immediate != nil) (*delivered)[i] = 1;
        if (i == 40) nv::image::apple::trim_all_image_caches(NV_MEMORY_PRESSURE_CRITICAL);
      }
      for (int round = 0; round < 200 && std::count(delivered->begin(), delivered->end(), 1) < 80; ++round) {
        settle(nv::image::apple::shared_image_cache());
      }
      CHECK(std::count(delivered->begin(), delivered->end(), 1) == 80);
    }

    // 7c. OS pressure reaches every live cache (shared + per-reconciler), not just the shared one.
    {
      const std::string uri = write_temp_png(make_test_png(64, 64, 3, 3, 3), "registry");
      const size_t before = nv::image::apple::live_image_cache_count();
      auto a = std::make_unique<nv::image::apple::AppleImageCache>(8u, 1u << 20);
      nv::image::apple::AppleImageCache b(8u, 1u << 20);
      CHECK(nv::image::apple::live_image_cache_count() == before + 2u);
      (void)a->image_for_source(uri);
      (void)b.image_for_source(uri);
      CHECK(a->size() == 1u && b.size() == 1u);
      nv::image::apple::trim_all_image_caches(NV_MEMORY_PRESSURE_CRITICAL);
      CHECK(a->size() == 0u && b.size() == 0u);
      a.reset();
      CHECK(nv::image::apple::live_image_cache_count() == before + 1u);
    }

    // 7d. Requests before natural dimensions are known share one decode, and an oversized bucket
    //     is drawn as a placeholder while the right size decodes.
    {
      const std::string uri = write_temp_png(make_test_png(2000, 1500, 7, 7, 7), "dims");
      nv::image::apple::AppleImageCache cache(16u, 64u * 1024u * 1024u);
      auto calls = std::make_shared<std::atomic<int>>(0);
      void (^count)(NvPlatformImage *) = ^(NvPlatformImage *) { calls->fetch_add(1); };
      (void)cache.lookup_or_load_source(uri, CGSizeMake(200, 400), NV_IMAGE_FIT_CONTAIN, true, count);
      (void)cache.lookup_or_load_source(uri, CGSizeMake(600, 300), NV_IMAGE_FIT_CONTAIN, true, count);
      settle(cache);
      CHECK(calls->load() == 2);
      CHECK(cache.size() == 1u);
      (void)cache.lookup_or_load_source(uri, CGSizeMake(1024, 768), NV_IMAGE_FIT_CONTAIN, true, count);
      settle(cache);
      CHECK(cache.size() == 2u);
      NSImage *ph = cache.lookup_or_load_source(uri, CGSizeMake(64, 48), NV_IMAGE_FIT_CONTAIN, true, count);
      CHECK(ph != nil && max_backing_pixel_edge(ph) > 128u);
      settle(cache);
      NSImage *right = cache.lookup_or_load_source(uri, CGSizeMake(64, 48), NV_IMAGE_FIT_CONTAIN, true, count);
      CHECK(right != nil && max_backing_pixel_edge(right) <= 64u);
    }

    // 8. Destroying a cache with queued + running decodes neither blocks nor crashes.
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
        auto cache = std::make_unique<nv::image::apple::AppleImageCache>(
            8u, 64u * 1024u * 1024u, [hold, sentinel] { hold(); });
        sentinel.reset();
        for (int edge = 300; edge <= 1000; edge += 100) {
          (void)cache->lookup_or_load_source(uri, CGSizeMake(edge + round, edge), NV_IMAGE_FIT_CONTAIN,
                                             true, ^(NvPlatformImage *) {});
        }
        cache.reset();
        gate.open();
        CHECK(dispatch_semaphore_wait(freed, dispatch_time(DISPATCH_TIME_NOW, 30 * NSEC_PER_SEC)) == 0);
      }
    }

    // 9. Full-resolution fallback honors EXIF orientation (400x200 tagged 6 displays 200x400).
    {
      NSImage *img = nv::image::apple::decode_image_data(make_oriented_jpeg(400, 200, 6));
      CHECK(img != nil);
      CHECK(std::lround(img.size.width) == 200 && std::lround(img.size.height) == 400);
      CGImageRef cg = [img CGImageForProposedRect:nullptr context:nil hints:nil];
      CHECK(cg != nullptr && CGImageGetWidth(cg) == 200u && CGImageGetHeight(cg) == 400u);
    }

    // 10. `asset://` resolves under the bundle root (`<exe dir>/assets` for this unbundled binary) with
    //     the shared nativeview-assets policy: case-insensitive scheme, percent-decoding, no escapes.
    {
      const std::filesystem::path exeDir =
          std::filesystem::path(NSBundle.mainBundle.executablePath.fileSystemRepresentation).parent_path();
      const std::filesystem::path assets = exeDir / "assets";
      const std::string name = "nv asset " + std::to_string(getpid()) + ".png";
      std::filesystem::create_directories(assets / "icons");
      CHECK([make_test_png(64, 32, 1, 2, 3) writeToFile:@((assets / "icons" / name).c_str()) atomically:YES]);
      const std::filesystem::path outside = exeDir / ("nv_outside_" + std::to_string(getpid()) + ".png");
      CHECK([make_test_png(8, 8, 1, 2, 3) writeToFile:@(outside.c_str()) atomically:YES]);
      std::error_code ec;
      std::filesystem::create_symlink(outside, assets / ("escape_" + std::to_string(getpid()) + ".png"), ec);
      CHECK(!ec);

      std::string encoded = name;
      for (size_t at = 0; (at = encoded.find(' ', at)) != std::string::npos;) encoded.replace(at, 1, "%20");
      auto decode = [](const std::string &uri, NvAppleDecodedImage *out) {
        return nv_apple_image_decode_source(uri.data(), uri.size(), CGSizeZero, NV_APPLE_IMAGE_FIT_CONTAIN, -1, out);
      };
      for (const std::string &uri : std::vector<std::string>{" ASSET://icons/" + encoded, "asset://icons%2F" + encoded}) {
        NvAppleDecodedImage img{};
        CHECK(decode(uri, &img));
        CHECK(img.image != nullptr && CGImageGetWidth(img.image) == 64u && CGImageGetHeight(img.image) == 32u);
        if (img.image) CGImageRelease(img.image);
      }
      const std::string outsideName = outside.filename().string();
      const std::vector<std::string> rejected = {
          "asset://../" + outsideName, "asset://%2e%2e/" + outsideName,
          "asset://escape_" + std::to_string(getpid()) + ".png", "asset:///" + outside.string(),
          "asset://icons", "asset://missing.png", "asset://icons%00/" + encoded, "asset://icons\\" + encoded};
      for (const std::string &uri : rejected) {
        NvAppleDecodedImage img{};
        CHECK(!decode(uri, &img));
        CHECK(img.image == nullptr);
      }

      nv::image::apple::AppleImageCache cache(4u, 4u * 1024u * 1024u);
      auto ready = std::make_shared<std::atomic<int>>(0);
      (void)cache.lookup_or_load_source("asset://icons/" + encoded, CGSizeMake(64, 32), NV_IMAGE_FIT_CONTAIN, true,
                                        ^(NvPlatformImage *img) {
                                          if (img != nil) ready->fetch_add(1);
                                        });
      cache.drain();
      for (int i = 0; i < 50 && ready->load() == 0; ++i) {
        [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
      }
      CHECK(ready->load() == 1);
      std::filesystem::remove_all(assets, ec);
      std::filesystem::remove(outside, ec);
    }

    // 11. Off-UI HTTP/1.1 fetch, NSURLCache disk cache, SSRF/HTML rejection, resize_multiplier & prefetch.
    {
      CHECK(std::fabs(nv_apple_image_clamp_resize_multiplier(NAN) - 1.0f) < 1e-5f);
      CHECK(std::fabs(nv_apple_image_clamp_resize_multiplier(0.05f) - 0.25f) < 1e-5f);
      CHECK(std::fabs(nv_apple_image_clamp_resize_multiplier(8.0f) - 4.0f) < 1e-5f);
      CHECK(nv_apple_image_compute_target_bucket_scaled(CGSizeMake(4000, 2000), CGSizeMake(200, 200),
                                                        NV_APPLE_IMAGE_FIT_CONTAIN, 2.0f) == 512u);

      nv_apple_image_http_cache_clear();
      NSData *png = make_test_png(600u, 400u, 0x10u, 0xA0u, 0xC8u);
      CHECK(png != nil && png.length > 0u);

      const int lfd = ::socket(AF_INET, SOCK_STREAM, 0);
      CHECK(lfd >= 0);
      int yes = 1;
      ::setsockopt(lfd, SOL_SOCKET, SO_REUSEADDR, &yes, sizeof(yes));
      sockaddr_in addr{};
      addr.sin_family = AF_INET;
      addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
      addr.sin_port = 0;
      CHECK(::bind(lfd, reinterpret_cast<sockaddr *>(&addr), sizeof(addr)) == 0);
      socklen_t alen = sizeof(addr);
      CHECK(::getsockname(lfd, reinterpret_cast<sockaddr *>(&addr), &alen) == 0);
      const uint16_t port = ntohs(addr.sin_port);
      CHECK(::listen(lfd, 8) == 0);

      auto hits = std::make_shared<std::atomic<int>>(0);
      std::vector<uint8_t> pngVec(static_cast<const uint8_t *>(png.bytes),
                                  static_cast<const uint8_t *>(png.bytes) + png.length);
      std::thread srv([lfd, hits, pngVec]() {
        for (int i = 0; i < 4; ++i) {
          const int cfd = ::accept(lfd, nullptr, nullptr);
          if (cfd < 0) break;
          char req[2048]{};
          const ssize_t n = ::recv(cfd, req, sizeof(req) - 1, 0);
          std::string s(req, n > 0 ? static_cast<size_t>(n) : 0u);
          std::string path = "/";
          if (const auto sp1 = s.find(' '); sp1 != std::string::npos) {
            if (const auto sp2 = s.find(' ', sp1 + 1); sp2 != std::string::npos) {
              path = s.substr(sp1 + 1, sp2 - sp1 - 1);
            }
          }
          std::string resp;
          if (path == "/redirect.png") {
            resp = "HTTP/1.1 302 Found\r\nLocation: /photo.png\r\nCache-Control: public, max-age=3600\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            (void)::send(cfd, resp.data(), resp.size(), 0);
          } else if (path == "/photo.png") {
            hits->fetch_add(1);
            resp = "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nCache-Control: public, max-age=3600\r\nContent-Length: " +
                   std::to_string(pngVec.size()) + "\r\nConnection: close\r\n\r\n";
            (void)::send(cfd, resp.data(), resp.size(), 0);
            (void)::send(cfd, pngVec.data(), pngVec.size(), 0);
          } else if (path == "/ssrf") {
            resp = "HTTP/1.1 302 Found\r\nLocation: file:///etc/passwd\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            (void)::send(cfd, resp.data(), resp.size(), 0);
          } else {
            resp = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 13\r\nConnection: close\r\n\r\n<html>no</html>";
            (void)::send(cfd, resp.data(), resp.size(), 0);
          }
          ::close(cfd);
        }
        ::close(lfd);
      });

      nv::image::apple::AppleImageCache cache(8u, 8u * 1024u * 1024u);
      const std::string base = "http://127.0.0.1:" + std::to_string(port);
      CHECK(cache.lookup_or_load_source(base + "/ssrf", CGSizeMake(120, 80), NV_IMAGE_FIT_CONTAIN, false, nil) == nil);
      CHECK(cache.lookup_or_load_source(base + "/error.html", CGSizeMake(120, 80), NV_IMAGE_FIT_CONTAIN, false, nil) == nil);

      const std::string url = base + "/redirect.png";
      cache.prefetch_source(url, CGSizeMake(120, 80), NV_IMAGE_FIT_CONTAIN, 1.0f);
      cache.drain();
      CHECK(hits->load() == 1);
      NvPlatformImage *hit = cache.lookup_or_load_source_scaled(url, CGSizeMake(120, 80), NV_IMAGE_FIT_CONTAIN, 1.0f, false, nil);
      CHECK(hit != nil);

      // Cold second cache requesting 2.0x zoom hits NSURLCache with 0 extra HTTP requests.
      nv::image::apple::AppleImageCache cache2(8u, 8u * 1024u * 1024u);
      NvPlatformImage *zoomHit = cache2.lookup_or_load_source_scaled(url, CGSizeMake(120, 80), NV_IMAGE_FIT_CONTAIN, 2.0f, false, nil);
      CHECK(zoomHit != nil);
      CHECK(hits->load() == 1);
      nv_apple_image_http_cache_clear();
      srv.join();
    }

    // 11. Zero-copy `nv_apple_image_decode_cfdata` + safe raw-pointer `nv_apple_image_decode_data`
    //     after poisoning/freeing caller buffer.
    {
      NSData *png = make_test_png(128, 128, 0x20, 0x40, 0x90);
      uint8_t *buf = static_cast<uint8_t *>(std::malloc(png.length));
      std::memcpy(buf, png.bytes, png.length);
      NvAppleDecodedImage dec{};
      CHECK(nv_apple_image_decode_data(buf, png.length, CGSizeZero, NV_APPLE_IMAGE_FIT_NONE, -1, &dec));
      CHECK(dec.image != nullptr);
      // Poison + free raw caller buffer; CGImageRef must still draw exact pixels cleanly.
      std::memset(buf, 0xDE, png.length);
      std::free(buf);
      uint8_t px[4] = {0, 0, 0, 0};
      CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
      CGContextRef ctx = CGBitmapContextCreate(px, 1, 1, 8, 4, cs, kCGImageAlphaPremultipliedLast);
      CGContextDrawImage(ctx, CGRectMake(0, 0, 1, 1), dec.image);
      CGContextRelease(ctx);
      CGColorSpaceRelease(cs);
      CGImageRelease(dec.image);
      CHECK(px[2] == 0x90 && px[3] == 0xFF);

      // Zero-copy CFData decode retains immutable NSData directly with zero extra copy.
      NvAppleDecodedImage cfdec{};
      CHECK(nv_apple_image_decode_cfdata((__bridge CFDataRef)png, CGSizeZero, NV_APPLE_IMAGE_FIT_NONE, -1, &cfdec));
      CHECK(cfdec.image != nullptr);
      CGImageRelease(cfdec.image);
    }
  }

  if (gFailures > 0) {
    std::fprintf(stderr, "apple_image_cache_test: %d failure(s)\n", gFailures);
    return 1;
  }
  std::printf("apple_image_cache_test: OK\n");
  return 0;
}
