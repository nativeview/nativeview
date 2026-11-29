#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

#import "NveAppleImageCache.h"

#include <atomic>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <filesystem>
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

    // 6. Over-budget decodes never notify (no repaint -> miss -> re-decode loop).
    {
      const std::string uri = write_temp_png(make_test_png(1024, 768, 1, 2, 3), "budget");
      nve::apple::AppleImageCache cache(8u, 16u * 1024u);
      auto ready = std::make_shared<std::atomic<int>>(0);
      (void)cache.lookup_or_load_source(uri, CGSizeMake(512, 384), nve::apple::ImageResizeMode::Contain, true,
                                        ^(NvePlatformImage *) { ready->fetch_add(1); });
      settle(cache);
      CHECK(ready->load() == 0);
      CHECK(cache.size() == 0u);
    }

    // 7. A post-`Critical` request for the same key is never swallowed by the stale worker.
    {
      const std::string uri = write_temp_png(make_test_png(2048, 1536, 9, 9, 9), "gen");
      nve::apple::AppleImageCache cache(16u, 64u * 1024u * 1024u);
      auto ready = std::make_shared<std::atomic<int>>(0);
      const CGSize target = CGSizeMake(300, 225);
      (void)cache.lookup_or_load_source(uri, target, nve::apple::ImageResizeMode::Contain, true,
                                        ^(NvePlatformImage *) { ready->fetch_add(1); });
      cache.trim_memory(nve::apple::MemoryPressureLevel::Critical);
      (void)cache.lookup_or_load_source(uri, target, nve::apple::ImageResizeMode::Contain, true,
                                        ^(NvePlatformImage *) { ready->fetch_add(1); });
      settle(cache);
      CHECK(ready->load() == 1);
      CHECK(cache.size() == 1u);
    }

    // 8. Destroying a cache with queued + running decodes neither blocks nor crashes.
    {
      const std::string uri = write_temp_png(make_test_png(1024, 1024, 5, 5, 5), "dealloc");
      for (int round = 0; round < 4; ++round) {
        auto cache = std::make_unique<nve::apple::AppleImageCache>(8u, 64u * 1024u * 1024u);
        for (int edge = 300; edge <= 1000; edge += 100) {
          (void)cache->lookup_or_load_source(uri, CGSizeMake(edge + round, edge), nve::apple::ImageResizeMode::Contain,
                                             true, ^(NvePlatformImage *) {});
        }
        cache.reset();
      }
      std::this_thread::sleep_for(std::chrono::milliseconds(200));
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
