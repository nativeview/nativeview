// Test-only Apple IOSurface helper (kept strictly out of production `frame_store.{hpp,cpp}`).
#pragma once

#include <nv/gpu_canvas/frame_store.hpp>

#include <cstddef>
#include <cstdint>
#include <cstring>
#include <span>

#if defined(__APPLE__)
#include <CoreFoundation/CoreFoundation.h>
#include <IOSurface/IOSurfaceRef.h>
#endif

namespace nv::gpu_canvas::testing {

/// Standard `kCVPixelFormatType_32BGRA` FourCC (`'BGRA'`) without multi-character literals.
inline constexpr uint32_t kPixelFormat32Bgra = 0x42475241u;

/// On Apple, creates a real BGRA8 `IOSurface`, writes `bgra_pixels`, publishes it into `store`,
/// and immediately releases the producer's `CFRelease` reference (simulating `dlclose`).
/// Returns `false` on non-Apple platforms or invalid input.
[[nodiscard]] inline bool publish_test_iosurface_bgra_if_supported(
    FrameStore& store,
    NvSurfaceToken owner,
    uint32_t surface_id,
    uint32_t width,
    uint32_t height,
    uint64_t frame_seq,
    std::span<const uint8_t> bgra_pixels) {
#if defined(__APPLE__)
  if (surface_id == 0u || width == 0u || height == 0u || width > kMaxSurfaceDimension ||
      height > kMaxSurfaceDimension) {
    return false;
  }
  const size_t min_row = static_cast<size_t>(width) * 4u;
  if (bgra_pixels.size() < min_row * static_cast<size_t>(height)) return false;

  const int32_t w = static_cast<int32_t>(width);
  const int32_t h = static_cast<int32_t>(height);
  const int32_t bpe = 4;
  const int32_t bpr = static_cast<int32_t>(min_row);
  const uint32_t pixfmt = kPixelFormat32Bgra;
  CFNumberRef cf_w = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &w);
  CFNumberRef cf_h = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &h);
  CFNumberRef cf_bpe = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &bpe);
  CFNumberRef cf_bpr = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &bpr);
  CFNumberRef cf_fmt = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &pixfmt);
  const void* keys[] = {kIOSurfaceWidth, kIOSurfaceHeight, kIOSurfaceBytesPerElement,
                        kIOSurfaceBytesPerRow, kIOSurfacePixelFormat};
  const void* vals[] = {cf_w, cf_h, cf_bpe, cf_bpr, cf_fmt};
  CFDictionaryRef dict =
      CFDictionaryCreate(kCFAllocatorDefault, keys, vals, 5, &kCFTypeDictionaryKeyCallBacks,
                         &kCFTypeDictionaryValueCallBacks);
  CFRelease(cf_w);
  CFRelease(cf_h);
  CFRelease(cf_bpe);
  CFRelease(cf_bpr);
  CFRelease(cf_fmt);
  if (dict == nullptr) return false;

  IOSurfaceRef surf = IOSurfaceCreate(dict);
  CFRelease(dict);
  if (surf == nullptr) return false;

  bool wrote = false;
  if (IOSurfaceLock(surf, 0, nullptr) == KERN_SUCCESS) {
    auto* dst = static_cast<uint8_t*>(IOSurfaceGetBaseAddress(surf));
    const size_t dst_bpr = IOSurfaceGetBytesPerRow(surf);
    if (dst != nullptr && dst_bpr >= min_row) {
      for (uint32_t y = 0u; y < height; ++y) {
        std::memcpy(dst + static_cast<size_t>(y) * dst_bpr,
                    bgra_pixels.data() + static_cast<size_t>(y) * min_row, min_row);
      }
      wrote = true;
    }
    (void)IOSurfaceUnlock(surf, 0, nullptr);
  }
  if (!wrote) {
    CFRelease(surf);
    return false;
  }

  nv::hybrid::GpuFrameDescriptor desc{};
  desc.surfaceId = surface_id;
  desc.width = width;
  desc.height = height;
  desc.strideBytes = static_cast<uint32_t>(IOSurfaceGetBytesPerRow(surf));
  desc.backingKind = nv::hybrid::GpuSurfaceBackingKind::Iosurface;
  desc.pixelFormat = nv::hybrid::GpuSurfacePixelFormat::Bgra8;
  desc.frameSeq = frame_seq;
  desc.rawHandle = static_cast<uint64_t>(reinterpret_cast<uintptr_t>(surf));
  desc.auxHandle = static_cast<uint64_t>(IOSurfaceGetID(surf));
  const int32_t st = store.publish_gpu_frame(owner, desc);
  CFRelease(surf);
  return st == NV_MOD_OK;
#else
  (void)store;
  (void)owner;
  (void)surface_id;
  (void)width;
  (void)height;
  (void)frame_seq;
  (void)bgra_pixels;
  return false;
#endif
}

}  // namespace nv::gpu_canvas::testing
