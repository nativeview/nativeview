#import <nv/apple/offscreen_capture.h>

#if TARGET_OS_OSX
#import <CoreGraphics/CoreGraphics.h>
#import <Metal/Metal.h>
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

/// The offscreen capture window, drawn as the key window of an active app: a headless capture
/// shows what a user sees in the focused window (accent `bezelColor` on primary buttons, active
/// selection and focus colors), not the greyed inactive-window look of an un-ordered window in an
/// app that never activates.
@interface NvCaptureWindow : NSWindow
@end

@implementation NvCaptureWindow
- (BOOL)isKeyWindow { return YES; }
- (BOOL)isMainWindow { return YES; }
- (BOOL)canBecomeKeyWindow { return YES; }
- (BOOL)canBecomeMainWindow { return YES; }
@end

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

/// Renders `layer` (scaled by `scale`, origin at its top-left) with `CARenderer` into BGRA8
/// premultiplied rows, top row first. `CARenderer` runs the Core Animation render path, so layer
/// `filters`, `backgroundFilters` / `CABackdropLayer`, `compositingFilter`, IOSurface and Metal
/// contents appear as on screen, unlike `-renderInContext:`.
bool render_layer_bgra(CALayer *layer, CGFloat scale, uint32_t px_w, uint32_t px_h,
                       std::vector<uint8_t> &out, std::string *out_error) {
  id<MTLDevice> device = MTLCreateSystemDefaultDevice();
  if (device == nil) return fail_capture(out_error, "no Metal device");
  MTLTextureDescriptor *desc =
      [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm
                                                         width:px_w
                                                        height:px_h
                                                     mipmapped:NO];
  desc.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
  desc.storageMode = MTLStorageModeShared;
  id<MTLTexture> tex = [device newTextureWithDescriptor:desc];
  if (tex == nil) return fail_capture(out_error, "Metal texture creation failed");
  CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
  CARenderer *renderer =
      [CARenderer rendererWithMTLTexture:tex options:@{kCARendererColorSpace : (__bridge id)cs}];
  CGColorSpaceRelease(cs);
  if (renderer == nil) return fail_capture(out_error, "CARenderer creation failed");

  // Scale about the top-left corner for the capture, then restore the window's geometry.
  const CATransform3D prevTransform = layer.transform;
  const CGPoint prevAnchor = layer.anchorPoint;
  const CGPoint prevPosition = layer.position;
  [CATransaction begin];
  [CATransaction setDisableActions:YES];
  layer.anchorPoint = CGPointZero;
  layer.position = CGPointZero;
  layer.transform = CATransform3DMakeScale(scale, scale, 1.0);
  [CATransaction commit];
  [CATransaction flush];

  renderer.layer = layer;
  renderer.bounds = CGRectMake(0.0, 0.0, px_w, px_h);
  // The renderer reads the committed render tree: let a run-loop turn commit pending layer
  // changes (and decode layer contents) between frames, then render once more.
  for (int frame = 0; frame < 3; ++frame) {
    [renderer beginFrameAtTime:CACurrentMediaTime() timeStamp:nullptr];
    [renderer addUpdateRect:renderer.bounds];
    [renderer render];
    [renderer endFrame];
    [[NSRunLoop currentRunLoop] runMode:NSDefaultRunLoopMode
                             beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.01]];
  }
  renderer.layer = nil;

  [CATransaction begin];
  [CATransaction setDisableActions:YES];
  layer.transform = prevTransform;
  layer.anchorPoint = prevAnchor;
  layer.position = prevPosition;
  [CATransaction commit];
  [CATransaction flush];

  const size_t bpr = static_cast<size_t>(px_w) * 4u;
  out.assign(bpr * px_h, 0u);
  [tex getBytes:out.data() bytesPerRow:bpr fromRegion:MTLRegionMake2D(0, 0, px_w, px_h) mipmapLevel:0];
  if (layer.geometryFlipped) {
    // A flipped root lays sublayers out top-down, so the texture comes out bottom row first.
    std::vector<uint8_t> row(bpr);
    for (uint32_t y = 0; y < px_h / 2u; ++y) {
      uint8_t *a = out.data() + static_cast<size_t>(y) * bpr;
      uint8_t *b = out.data() + static_cast<size_t>(px_h - 1u - y) * bpr;
      std::memcpy(row.data(), a, bpr);
      std::memcpy(a, b, bpr);
      std::memcpy(b, row.data(), bpr);
    }
  }
  return true;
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
      tempWin = [[NvCaptureWindow alloc]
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

    CALayer *rootLayer = rootView.layer;
    if (rootLayer == nil) {
      restoreTempWin();
      return fail_capture(out_error, "rootView has no layer");
    }
    const bool ok = render_layer_bgra(rootLayer, cgScale, px_w, px_h, out_bgra, out_error);
    restoreTempWin();
    if (!ok) return false;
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
