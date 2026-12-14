/* Internal snapshot load/paint/save helpers for `packages/core/host-cxx/apple/fast_launch.m`. */
#ifndef NV_HOST_APPLE_FAST_LAUNCH_SNAPSHOT_H
#define NV_HOST_APPLE_FAST_LAUNCH_SNAPSHOT_H

#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <nv/host/platform/macos_fast_launch.h>
#include <nv/host/xxh64.h>

#include <fcntl.h>
#include <math.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

enum {
  kNvSnapMagic = 0x5053564Eu,
  kNvSnapVersion = 1u,
  kNvSnapMaxDim = 16384u,
};
static const uint64_t kNvSnapMaxPixelsBytes = 128ULL * 1024ULL * 1024ULL;

typedef struct NvSnapshotHeader {
  uint32_t magic;
  uint32_t version;
  uint64_t app_build_id;
  uint64_t env_hash;
  uint32_t content_w_dips;
  uint32_t content_h_dips;
  uint32_t px_w;
  uint32_t px_h;
  uint32_t bytes_per_row;
  float scale;
  float titlebar_h;
  uint8_t dark_mode;
  uint8_t pixel_format;
  uint8_t reserved[2];
  uint64_t header_xxh64;
} NvSnapshotHeader;
_Static_assert(sizeof(NvSnapshotHeader) == 64u, "NvSnapshotHeader must be 64 bytes");

typedef struct NvMappedSnapshot {
  void* mapping;
  size_t map_len;
  NvSnapshotHeader header;
} NvMappedSnapshot;

static uint64_t nv_hash_snapshot_header(const NvSnapshotHeader* h) {
  return nv_xxh64((const uint8_t*)h, offsetof(NvSnapshotHeader, header_xxh64),
                  UINT64_C(0x4E56534E41503031));
}

static double nv_default_titlebar_height(void) {
  if (@available(macOS 26.0, *)) return 32.0;
  if (@available(macOS 11.0, *)) return 28.0;
  return 22.0;
}

static CGBitmapInfo nv_bitmap_info_for_format(uint8_t fmt) {
  return fmt == NV_MACOS_FAST_LAUNCH_PIXELS_RGBA8_PREMUL
             ? (CGBitmapInfo)((uint32_t)kCGBitmapByteOrder32Big |
                              (uint32_t)kCGImageAlphaPremultipliedLast)
             : (CGBitmapInfo)((uint32_t)kCGBitmapByteOrder32Little |
                              (uint32_t)kCGImageAlphaPremultipliedFirst);
}

static void nv_unmap_snapshot(NvMappedSnapshot* snap) {
  if (snap->mapping && snap->mapping != MAP_FAILED && snap->map_len > 0u) {
    (void)munmap(snap->mapping, snap->map_len);
  }
  snap->mapping = NULL;
  snap->map_len = 0u;
}

static bool nv_load_snapshot(const char* frame0_path, const NvMacosFastLaunchConfig* cfg,
                             double scale, bool dark, NvMappedSnapshot* out) {
  memset(out, 0, sizeof(*out));
  if (!frame0_path || !frame0_path[0]) return false;
  const size_t n = strlen(frame0_path);
  char* snap_path = (char*)malloc(n + 6u);
  if (!snap_path) return false;
  memcpy(snap_path, frame0_path, n);
  memcpy(snap_path + n, ".snap", 6u);
  const int fd = open(snap_path, O_RDONLY);
  free(snap_path);
  if (fd < 0) return false;

  const uint64_t max_file_size = (uint64_t)sizeof(NvSnapshotHeader) + kNvSnapMaxPixelsBytes;
  struct stat st;
  if (fstat(fd, &st) != 0 || !S_ISREG(st.st_mode) ||
      st.st_size < (off_t)sizeof(NvSnapshotHeader) ||
      (uint64_t)st.st_size > max_file_size) {
    close(fd);
    return false;
  }
  const size_t file_size = (size_t)st.st_size;
  void* mapped = mmap(NULL, file_size, PROT_READ, MAP_PRIVATE, fd, 0);
  close(fd);
  if (mapped == MAP_FAILED) return false;

  NvSnapshotHeader hdr;
  memcpy(&hdr, mapped, sizeof(hdr));
  const uint64_t expected_px = (uint64_t)hdr.bytes_per_row * (uint64_t)hdr.px_h;
  const bool ok =
      hdr.magic == kNvSnapMagic && hdr.version == kNvSnapVersion &&
      hdr.header_xxh64 == nv_hash_snapshot_header(&hdr) &&
      hdr.content_w_dips == (uint32_t)cfg->content_width &&
      hdr.content_h_dips == (uint32_t)cfg->content_height &&
      hdr.px_w > 0u && hdr.px_w <= kNvSnapMaxDim &&
      hdr.px_h > 0u && hdr.px_h <= kNvSnapMaxDim &&
      (uint64_t)hdr.bytes_per_row >= (uint64_t)hdr.px_w * 4ULL &&
      hdr.dark_mode == (dark ? 1u : 0u) && fabs((double)hdr.scale - scale) < 0.05 &&
      (cfg->app_build_id == 0u || hdr.app_build_id == cfg->app_build_id) &&
      (cfg->env_hash == 0u || hdr.env_hash == cfg->env_hash) &&
      expected_px <= kNvSnapMaxPixelsBytes &&
      file_size == sizeof(NvSnapshotHeader) + (size_t)expected_px;
  if (!ok) {
    (void)munmap(mapped, file_size);
    return false;
  }
  out->mapping = mapped;
  out->map_len = file_size;
  out->header = hdr;
  return true;
}

static void nv_paint_skylight_surface(CGContextRef ctx, CGFloat frame_w, CGFloat frame_h,
                                      CGFloat content_h, CGFloat titlebar_h, bool dark,
                                      const uint8_t* pixels, uint32_t px_w, uint32_t px_h,
                                      uint32_t bpr, uint8_t pixel_format) {
  const CGRect full = CGRectMake(0.0, 0.0, frame_w, frame_h);
  CGContextClearRect(ctx, full);
  CGContextSaveGState(ctx);
  CGPathRef clip = CGPathCreateWithRoundedRect(full, 10.0, 10.0, NULL);
  if (clip) { CGContextAddPath(ctx, clip); CGContextClip(ctx); }

  const CGFloat bg = dark ? 0.118 : 0.965;
  CGContextSetRGBFillColor(ctx, bg, bg, dark ? 0.122 : 0.970, 1.0);
  CGContextFillRect(ctx, full);

  if (pixels && px_w > 0u && px_w <= kNvSnapMaxDim && px_h > 0u && px_h <= kNvSnapMaxDim &&
      (uint64_t)bpr >= (uint64_t)px_w * 4ULL) {
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!cs) cs = CGColorSpaceCreateDeviceRGB();
    if (cs) {
      CGDataProviderRef prov =
          CGDataProviderCreateWithData(NULL, pixels, (size_t)bpr * (size_t)px_h, NULL);
      if (prov) {
        CGImageRef img = CGImageCreate(px_w, px_h, 8u, 32u, bpr, cs,
                                       nv_bitmap_info_for_format(pixel_format), prov, NULL, true,
                                       kCGRenderingIntentDefault);
        if (img) {
          CGContextDrawImage(ctx, CGRectMake(0.0, 0.0, frame_w, content_h), img);
          CGImageRelease(img);
        }
        CGDataProviderRelease(prov);
      }
      CGColorSpaceRelease(cs);
    }
  }

  const CGFloat tb = dark ? 0.172 : 0.922;
  CGContextSetRGBFillColor(ctx, tb, tb, dark ? 0.180 : 0.929, 1.0);
  CGContextFillRect(ctx, CGRectMake(0.0, content_h, frame_w, titlebar_h));
  const CGFloat line = dark ? 1.0 : 0.0;
  CGContextSetRGBFillColor(ctx, line, line, line, dark ? 0.08 : 0.09);
  CGContextFillRect(ctx, CGRectMake(0.0, content_h, frame_w, 1.0));

  const CGFloat dot_y = content_h + titlebar_h * 0.5;
  const CGFloat dots[3][4] = {
      {20.0, 1.0, 0.373, 0.341},
      {40.0, 0.996, 0.737, 0.180},
      {60.0, 0.157, 0.784, 0.251},
  };
  for (int i = 0; i < 3; ++i) {
    CGContextSetRGBFillColor(ctx, dots[i][1], dots[i][2], dots[i][3], 0.9);
    CGContextFillEllipseInRect(ctx, CGRectMake(dots[i][0] - 6.0, dot_y - 6.0, 12.0, 12.0));
  }

  if (clip) {
    CGContextAddPath(ctx, clip);
    CGContextSetRGBStrokeColor(ctx, line, line, line, dark ? 0.16 : 0.14);
    CGContextSetLineWidth(ctx, 1.0);
    CGContextStrokePath(ctx);
    CGPathRelease(clip);
  }
  CGContextRestoreGState(ctx);
}

#endif /* NV_HOST_APPLE_FAST_LAUNCH_SNAPSHOT_H */
