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
  }

  if (gFailures > 0) {
    std::fprintf(stderr, "apple_image_cache_test: %d failure(s)\n", gFailures);
    return 1;
  }
  std::printf("apple_image_cache_test: OK\n");
  return 0;
}
