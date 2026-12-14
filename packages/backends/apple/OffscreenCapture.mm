#import <nv/apple/offscreen_capture.h>

#if TARGET_OS_OSX
#import <CoreGraphics/CoreGraphics.h>
#import <IOSurface/IOSurfaceRef.h>
#import <ImageIO/ImageIO.h>
#import <QuartzCore/QuartzCore.h>

#include <nv/host/launch_options.hpp>
#include <nv/host/platform/macos_fast_launch.h>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <string>
#include <vector>

namespace nv::apple {

namespace {

bool fail_capture(std::string *out_error, std::string msg) {
  if (out_error != nullptr) *out_error = std::move(msg);
  return false;
}

void prepare_layer_tree_scale(CALayer *layer, CGFloat scale) {
  if (layer == nil) return;
  layer.contentsScale = scale;
  for (CALayer *sub in layer.sublayers) {
    prepare_layer_tree_scale(sub, scale);
  }
}

void prepare_view_tree(NSView *view, CGFloat scale) {
  if (view == nil) return;
  view.wantsLayer = YES;
  if (view.layer != nil) prepare_layer_tree_scale(view.layer, scale);
  for (NSView *sub in view.subviews) {
    prepare_view_tree(sub, scale);
  }
}

CGRect to_cg_rect(CGRect layerRect, bool rootFlipped, CGFloat scale, uint32_t pxH) {
  const CGFloat x = layerRect.origin.x * scale;
  const CGFloat w = layerRect.size.width * scale;
  const CGFloat h = layerRect.size.height * scale;
  const CGFloat y = rootFlipped ? (static_cast<CGFloat>(pxH) - (layerRect.origin.y + layerRect.size.height) * scale)
                                : (layerRect.origin.y * scale);
  return CGRectMake(x, y, w, h);
}

CGRect apply_gravity(CGRect dst, CGFloat srcW, CGFloat srcH, CALayerContentsGravity gravity) {
  if (srcW <= 0.0 || srcH <= 0.0 || dst.size.width <= 0.0 || dst.size.height <= 0.0) return dst;
  if ([gravity isEqualToString:kCAGravityResizeAspect] || [gravity isEqualToString:kCAGravityResizeAspectFill]) {
    const CGFloat sx = dst.size.width / srcW;
    const CGFloat sy = dst.size.height / srcH;
    const CGFloat s = [gravity isEqualToString:kCAGravityResizeAspect] ? std::min(sx, sy) : std::max(sx, sy);
    const CGFloat rw = srcW * s;
    const CGFloat rh = srcH * s;
    return CGRectMake(dst.origin.x + (dst.size.width - rw) * 0.5,
                      dst.origin.y + (dst.size.height - rh) * 0.5, rw, rh);
  }
  return dst;
}

CGImageRef create_cgimage_from_iosurface(IOSurfaceRef surf) {
  if (surf == nullptr) return nullptr;
  if (IOSurfaceLock(surf, kIOSurfaceLockReadOnly, nullptr) != kIOReturnSuccess) return nullptr;
  const size_t w = IOSurfaceGetWidth(surf);
  const size_t h = IOSurfaceGetHeight(surf);
  const size_t bpr = IOSurfaceGetBytesPerRow(surf);
  const void *base = IOSurfaceGetBaseAddress(surf);
  const OSType fmt = IOSurfaceGetPixelFormat(surf);

  CGImageRef img = nullptr;
  if (w > 0u && h > 0u && bpr >= w * 4u && base != nullptr) {
    const size_t total = bpr * h;
    CFDataRef data = CFDataCreate(kCFAllocatorDefault, static_cast<const UInt8 *>(base),
                                  static_cast<CFIndex>(total));
    if (data != nullptr) {
      CGDataProviderRef provider = CGDataProviderCreateWithCFData(data);
      CFRelease(data);
      if (provider != nullptr) {
        CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        if (cs == nullptr) cs = CGColorSpaceCreateDeviceRGB();
        if (cs != nullptr) {
          // `'RGBA'` (0x52474241) vs `'BGRA'` (0x42475241, default Apple IOSurface format).
          const bool isRgba = (fmt == static_cast<OSType>('RGBA'));
          const CGBitmapInfo info =
              isRgba ? static_cast<CGBitmapInfo>(static_cast<uint32_t>(kCGBitmapByteOrder32Big) |
                                                 static_cast<uint32_t>(kCGImageAlphaPremultipliedLast))
                     : static_cast<CGBitmapInfo>(static_cast<uint32_t>(kCGBitmapByteOrder32Little) |
                                                 static_cast<uint32_t>(kCGImageAlphaPremultipliedFirst));
          img = CGImageCreate(w, h, 8u, 32u, bpr, cs, info, provider, nullptr, true,
                              kCGRenderingIntentDefault);
          CGColorSpaceRelease(cs);
        }
        CGDataProviderRelease(provider);
      }
    }
  }
  IOSurfaceUnlock(surf, kIOSurfaceLockReadOnly, nullptr);
  return img;
}

void composite_calayer_tree(CGContextRef ctx, CALayer *layer, CALayer *rootLayer, bool rootFlipped,
                            CGFloat scale, uint32_t pxH, CGFloat parentAlpha) {
  if (layer == nil || layer.hidden) return;
  const CGFloat effAlpha = parentAlpha * static_cast<CGFloat>(layer.opacity);
  if (effAlpha <= 0.001) return;

  const CGRect rectInRoot = [layer convertRect:layer.bounds toLayer:rootLayer];
  const CGRect cgBox = to_cg_rect(rectInRoot, rootFlipped, scale, pxH);

  const id contents = layer.contents;
  const bool isIoSurface =
      contents != nil && CFGetTypeID((__bridge CFTypeRef)contents) == IOSurfaceGetTypeID();
  if (isIoSurface) {
    CGContextSaveGState(ctx);
    CGContextSetAlpha(ctx, effAlpha);
    if (layer.masksToBounds && cgBox.size.width > 0.0 && cgBox.size.height > 0.0) {
      const CGFloat rad = std::min(layer.cornerRadius * scale,
                                   0.5 * std::min(cgBox.size.width, cgBox.size.height));
      if (rad > 0.0) {
        CGPathRef path = CGPathCreateWithRoundedRect(cgBox, rad, rad, nullptr);
        CGContextAddPath(ctx, path);
        CGContextClip(ctx);
        CGPathRelease(path);
      } else {
        CGContextClipToRect(ctx, cgBox);
      }
    }
    CGImageRef surfImg = create_cgimage_from_iosurface((__bridge IOSurfaceRef)contents);
    if (surfImg != nullptr) {
      const CGRect drawRect =
          apply_gravity(cgBox, static_cast<CGFloat>(CGImageGetWidth(surfImg)),
                        static_cast<CGFloat>(CGImageGetHeight(surfImg)), layer.contentsGravity);
      CGContextDrawImage(ctx, drawRect, surfImg);
      CGImageRelease(surfImg);
    }
    CGContextRestoreGState(ctx);
  }

  NSArray<CALayer *> *subs = layer.sublayers;
  if (subs.count == 0u) return;
  std::vector<CALayer *> ordered;
  ordered.reserve(subs.count);
  for (CALayer *s in subs) ordered.push_back(s);
  std::stable_sort(ordered.begin(), ordered.end(),
                   [](CALayer *a, CALayer *b) { return a.zPosition < b.zPosition; });
  for (CALayer *sub : ordered) {
    composite_calayer_tree(ctx, sub, rootLayer, rootFlipped, scale, pxH, effAlpha);
  }
}

}  // namespace

bool capture_view_to_bgra(NSView *rootView, int width_dips, int height_dips, float scale,
                          std::vector<uint8_t> &out_bgra, uint32_t &out_px_w, uint32_t &out_px_h,
                          std::string *out_error) {
  if (rootView == nil) return fail_capture(out_error, "rootView is null");
  uint32_t px_w = 0u;
  uint32_t px_h = 0u;
  if (!nv::host::resolve_screenshot_px(width_dips, height_dips, scale, px_w, px_h)) {
    return fail_capture(out_error, "screenshot pixel size must be 1..16384 px");
  }

  @autoreleasepool {
    NSWindow *tempWin = nil;
    NSView *prevSuperview = rootView.superview;
    const NSRect prevFrame = rootView.frame;
    if (rootView.window == nil) {
      tempWin = [[NSWindow alloc]
          initWithContentRect:NSMakeRect(0.0, 0.0, static_cast<CGFloat>(width_dips),
                                         static_cast<CGFloat>(height_dips))
                    styleMask:NSWindowStyleMaskBorderless
                      backing:NSBackingStoreBuffered
                        defer:NO];
      tempWin.releasedWhenClosed = NO;
      tempWin.opaque = NO;
      tempWin.backgroundColor = NSColor.clearColor;
      rootView.frame =
          NSMakeRect(0.0, 0.0, static_cast<CGFloat>(width_dips), static_cast<CGFloat>(height_dips));
      tempWin.contentView = rootView;
    }

    auto restoreTempWin = [&]() {
      if (tempWin != nil) {
        tempWin.contentView = nil;
        [tempWin close];
        if (prevSuperview != nil) {
          rootView.frame = prevFrame;
          [prevSuperview addSubview:rootView];
        }
      }
    };

    const CGFloat cgScale = static_cast<CGFloat>(scale);
    prepare_view_tree(rootView, cgScale);
    [rootView setNeedsLayout:YES];
    [rootView layoutSubtreeIfNeeded];
    if (rootView.window != nil) [rootView.window layoutIfNeeded];
    [rootView setNeedsDisplay:YES];
    [rootView displayIfNeeded];
    [CATransaction flush];

    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (cs == nullptr) cs = CGColorSpaceCreateDeviceRGB();
    if (cs == nullptr) {
      restoreTempWin();
      return fail_capture(out_error, "CGColorSpace creation failed");
    }

    const size_t bpr = static_cast<size_t>(px_w) * 4u;
    const size_t total = bpr * static_cast<size_t>(px_h);
    out_bgra.assign(total, 0u);
    const CGBitmapInfo bitmapInfo = static_cast<CGBitmapInfo>(
        static_cast<uint32_t>(kCGBitmapByteOrder32Little) |
        static_cast<uint32_t>(kCGImageAlphaPremultipliedFirst));
    CGContextRef ctx = CGBitmapContextCreate(out_bgra.data(), px_w, px_h, 8u, bpr, cs, bitmapInfo);
    CGColorSpaceRelease(cs);
    if (ctx == nullptr) {
      out_bgra.clear();
      restoreTempWin();
      return fail_capture(out_error, "CGBitmapContextCreate failed");
    }

    if (CALayer *rootLayer = rootView.layer; rootLayer != nil) {
      CGContextSaveGState(ctx);
      if (rootLayer.geometryFlipped) {
        CGContextTranslateCTM(ctx, 0.0, static_cast<CGFloat>(px_h));
        CGContextScaleCTM(ctx, cgScale, -cgScale);
      } else {
        CGContextScaleCTM(ctx, cgScale, cgScale);
      }
      [rootLayer renderInContext:ctx];
      CGContextRestoreGState(ctx);
    }

    if (CALayer *rootLayer = rootView.layer; rootLayer != nil) {
      const bool rootFlipped = rootLayer.geometryFlipped || rootView.isFlipped;
      composite_calayer_tree(ctx, rootLayer, rootLayer, rootFlipped, cgScale, px_h, 1.0);
    }

    CGContextRelease(ctx);
    restoreTempWin();
    out_px_w = px_w;
    out_px_h = px_h;
    return true;
  }
}

bool save_view_frame0_snapshot(NSString *frame0_path, NSView *rootView, NSWindow *window,
                               float scale, uint64_t app_build_id, uint64_t env_hash,
                               bool dark_mode) noexcept {
  if (frame0_path.length == 0u || rootView == nil) return false;
  const int w_dips = static_cast<int>(std::lround(rootView.bounds.size.width));
  const int h_dips = static_cast<int>(std::lround(rootView.bounds.size.height));
  if (w_dips < 1 || h_dips < 1) return false;
  std::vector<uint8_t> bgra;
  uint32_t px_w = 0u, px_h = 0u;
  if (!capture_view_to_bgra(rootView, w_dips, h_dips, scale, bgra, px_w, px_h, nullptr)) return false;
  return nv_macos_fast_launch_save_snapshot(
      frame0_path.UTF8String, bgra.data(), px_w, px_h, px_w * 4u,
      NV_MACOS_FAST_LAUNCH_PIXELS_BGRA8_PREMUL, w_dips, h_dips, scale, 0.0f,
      app_build_id, env_hash, dark_mode, (__bridge void *)window);
}

bool capture_view_to_png(NSView *rootView, int width_dips, int height_dips, float scale,
                         std::string_view out_png_path, std::string *out_error) {
  if (out_png_path.empty()) return fail_capture(out_error, "empty PNG output path");
  std::vector<uint8_t> bgra;
  uint32_t px_w = 0u;
  uint32_t px_h = 0u;
  if (!capture_view_to_bgra(rootView, width_dips, height_dips, scale, bgra, px_w, px_h, out_error)) {
    return false;
  }

  @autoreleasepool {
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (cs == nullptr) cs = CGColorSpaceCreateDeviceRGB();
    if (cs == nullptr) return fail_capture(out_error, "CGColorSpace creation failed");
    const CGBitmapInfo bitmapInfo = static_cast<CGBitmapInfo>(
        static_cast<uint32_t>(kCGBitmapByteOrder32Little) |
        static_cast<uint32_t>(kCGImageAlphaPremultipliedFirst));
    CGDataProviderRef provider =
        CGDataProviderCreateWithData(nullptr, bgra.data(), bgra.size(), nullptr);
    if (provider == nullptr) {
      CGColorSpaceRelease(cs);
      return fail_capture(out_error, "CGDataProviderCreateWithData failed");
    }
    CGImageRef finalImg =
        CGImageCreate(px_w, px_h, 8u, 32u, static_cast<size_t>(px_w) * 4u, cs, bitmapInfo,
                      provider, nullptr, true, kCGRenderingIntentDefault);
    CGDataProviderRelease(provider);
    CGColorSpaceRelease(cs);
    if (finalImg == nullptr) return fail_capture(out_error, "CGImageCreate failed");

    NSString *nsPath = [[NSString alloc] initWithBytes:out_png_path.data()
                                                length:out_png_path.size()
                                              encoding:NSUTF8StringEncoding];
    if (nsPath == nil) {
      CGImageRelease(finalImg);
      return fail_capture(out_error, "invalid UTF-8 PNG output path");
    }
    NSURL *url = [NSURL fileURLWithPath:nsPath];
    CGImageDestinationRef dest =
        CGImageDestinationCreateWithURL((__bridge CFURLRef)url, CFSTR("public.png"), 1u, nullptr);
    if (dest == nullptr) {
      CGImageRelease(finalImg);
      return fail_capture(out_error, "CGImageDestinationCreateWithURL failed");
    }
    CGImageDestinationAddImage(dest, finalImg, nullptr);
    const bool finalized = CGImageDestinationFinalize(dest);
    CFRelease(dest);
    CGImageRelease(finalImg);
    if (!finalized) return fail_capture(out_error, "CGImageDestinationFinalize failed");
    return true;
  }
}

}  // namespace nv::apple
#endif
