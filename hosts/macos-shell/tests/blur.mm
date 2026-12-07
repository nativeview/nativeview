// Real AppKit offscreen verification for `packages/modules/blur/apple` (`NvAppleBlurSurfaceView` /
// `NSVisualEffectView`): mounting, all 6 materials + invalid fallback, bounds/radius/intensity/
// opacity/visibility/tint updates, offscreen bitmap compositing over a backdrop, and leak-free
// teardown under ARC + ASan/UBSan.
#include <nv/blur/nv_blur_tables.generated.h>

#include <nv/macos_shell/testing/harness.hpp>

#import <nv/blur/apple/surface_view.h>

#include <cmath>
#include <limits>
#include <vector>

namespace {

constexpr uint32_t kRoot = 1u;
constexpr uint32_t kBackdrop = 2u;
constexpr uint32_t kBlur = 3u;
constexpr uint32_t kChild = 4u;

NSData *data_from_span(std::span<const uint8_t> s) {
  return [NSData dataWithBytes:s.data() length:s.size()];
}

void set_box(nv::host::Nv02Writer &w, uint32_t node, float left, float top, float width, float height) {
  CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE));
  CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, nv::host::length_points(left)));
  CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, nv::host::length_points(top)));
  CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(width)));
  CHECK(w.set(node, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(height)));
}

NSBitmapImageRep *render_offscreen(NSView *view) {
  const NSSize size = view.bounds.size;
  NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:nullptr
                                                                  pixelsWide:static_cast<NSInteger>(size.width)
                                                                  pixelsHigh:static_cast<NSInteger>(size.height)
                                                               bitsPerSample:8
                                                             samplesPerPixel:4
                                                                    hasAlpha:YES
                                                                    isPlanar:NO
                                                              colorSpaceName:NSDeviceRGBColorSpace
                                                                 bytesPerRow:0
                                                                bitsPerPixel:0];
  rep.size = size;
  [view cacheDisplayInRect:view.bounds toBitmapImageRep:rep];
  return rep;
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    __weak NvAppleBlurSurfaceView *weakBlur = nil;

    @autoreleasepool {
      RCTNvMacComponentView *rootView = make_view();
      [rootView registerTablePlugin:nv::blur::apple::make_blur_table_plugin()];
      NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 400, 300)
                                                     styleMask:NSWindowStyleMaskTitled
                                                       backing:NSBackingStoreBuffered
                                                         defer:NO];
      window.contentView = rootView;
      NvAppleComponentHost *host = rootView.nvHost;
      [host updateSurfaceWidth:400.0f height:300.0f scaleFactor:1.0f];

      nv::host::Nv02Writer w;
      w.create(kRoot);
      w.create(kBackdrop);
      w.create(kBlur);
      w.create(kChild);
      w.set_children(kRoot, std::array<uint32_t, 2>{kBackdrop, kBlur});
      w.set_children(kBlur, std::array<uint32_t, 1>{kChild});

      CHECK(w.set(kRoot, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(400.0f)));
      CHECK(w.set(kRoot, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(300.0f)));

      // Red backdrop (r=230, g=30, b=30, a=255 -> packed LE 0xFF1E1EE6).
      set_box(w, kBackdrop, 0.0f, 0.0f, 300.0f, 200.0f);
      CHECK(w.set(kBackdrop, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, 0xFF1E1EE6u));

      // Blur surface with radius=12, UltraThin, intensity=0.75, base opacity=0.8 -> alpha=0.6.
      // Tint: r=20, g=80, b=220, a=255 -> 0xFFDC5014.
      set_box(w, kBlur, 20.0f, 20.0f, 160.0f, 80.0f);
      CHECK(w.set_f32(kBlur, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 12.0f));
      CHECK(w.set_f32(kBlur, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 0.8f));
      CHECK(w.set(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_MATERIAL, NV_BLUR_MATERIAL_ULTRA_THIN));
      CHECK(w.set_f32(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_INTENSITY, 0.75f));
      CHECK(w.set(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_TINT, 0xFFDC5014u));

      // Green child inside blur surface (r=20, g=220, b=40, a=255 -> 0xFF28DC14).
      set_box(w, kChild, 100.0f, 20.0f, 40.0f, 40.0f);
      CHECK(w.set(kChild, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, 0xFF28DC14u));

      CHECK([host submitNv02Frame:data_from_span(w.finish(1u))]);

      NSView *raw = [host nativeViewForNodeId:kBlur];
      CHECK([raw isKindOfClass:[NvAppleBlurSurfaceView class]]);
      CHECK([raw isKindOfClass:[NSVisualEffectView class]]);
      NvAppleBlurSurfaceView *blur = (NvAppleBlurSurfaceView *)raw;
      weakBlur = blur;

      // 1. Verify NSVisualEffectView mounting & compositing invariants.
      CHECK(blur.wantsLayer && blur.isFlipped);
      CHECK(blur.blendingMode == NSVisualEffectBlendingModeWithinWindow);
      CHECK(blur.state == NSVisualEffectStateActive);
      CHECK(blur.material == NSVisualEffectMaterialUnderPageBackground);
      CHECK(near(blur.frame.origin.x, 20.0) && near(blur.frame.origin.y, 20.0));
      CHECK(near(blur.frame.size.width, 160.0) && near(blur.frame.size.height, 80.0));
      CHECK(near(blur.layer.cornerRadius, 12.0));
      CHECK(std::fabs(blur.nvEffectiveAlpha - 0.6f) < 1e-4f);
      CHECK(std::fabs(static_cast<float>(blur.alphaValue) - 0.6f) < 1e-4f);
      CHECK(blur.nvTintOverlayView != nil);
      CHECK(near(blur.nvTintOverlayView.frame.size.width, 160.0));
      CHECK(near(blur.nvTintOverlayView.frame.size.height, 80.0));
      CHECK([blur.nvTintOverlayView hitTest:NSMakePoint(10.0, 10.0)] == nil);
      NSView *childView = [host nativeViewForNodeId:kChild];
      CHECK(childView != nil && childView.superview == blur);

      // 2. Sweep all 6 blur materials + invalid fallback + bounds/radius update.
      struct MatCase {
        uint32_t raw;
        NSVisualEffectMaterial expected;
      };
      const MatCase cases[] = {
          {NV_BLUR_MATERIAL_THIN, NSVisualEffectMaterialPopover},
          {NV_BLUR_MATERIAL_REGULAR, NSVisualEffectMaterialSidebar},
          {NV_BLUR_MATERIAL_THICK, NSVisualEffectMaterialHeaderView},
          {NV_BLUR_MATERIAL_CHROME, NSVisualEffectMaterialTitlebar},
          {NV_BLUR_MATERIAL_SYSTEM_MATERIAL, NSVisualEffectMaterialContentBackground},
          {NV_BLUR_MATERIAL_ULTRA_THIN, NSVisualEffectMaterialUnderPageBackground},
      };
      uint64_t rev = 2u;
      for (const auto &mc : cases) {
        CHECK(w.set(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_MATERIAL, mc.raw));
        CHECK([host submitNv02Frame:data_from_span(w.finish(rev++))]);
        CHECK(blur.material == mc.expected);
      }

      // Invalid 3-bit material (7u > NV_BLUR_MATERIAL_SYSTEM_MATERIAL=5) + NaN intensity through NV02 wire ingress
      // must clamp cleanly via BlurTablePlugin.
      CHECK(w.set(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_MATERIAL, 7u));
      CHECK(w.set_f32(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_INTENSITY,
                      std::numeric_limits<float>::quiet_NaN()));
      CHECK(w.set_none(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_TINT));
      CHECK([host submitNv02Frame:data_from_span(w.finish(rev++))]);
      CHECK(blur.material == NSVisualEffectMaterialSidebar);
      CHECK(std::fabs(blur.nvBlurIntensity - 1.0f) < 1e-4f);
      CHECK(!blur.nvHasTint);
      CGColorRef clearTintCg = blur.nvTintOverlayView.layer.backgroundColor;
      CHECK(clearTintCg != nullptr && CGColorGetAlpha(clearTintCg) < 0.01);

      // 3. Resize bounds, update corner radius, test zero-tint compositing first (no tint wash).
      set_box(w, kBlur, 20.0f, 20.0f, 240.0f, 110.0f);
      CHECK(w.set_f32(kBlur, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 20.0f));
      CHECK(w.set_f32(kBlur, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 1.0f));
      CHECK(w.set(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_MATERIAL, NV_BLUR_MATERIAL_REGULAR));
      CHECK(w.set_f32(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_INTENSITY, 1.0f));
      CHECK([host submitNv02Frame:data_from_span(w.finish(rev++))]);
      CHECK(near(blur.frame.size.width, 240.0) && near(blur.frame.size.height, 110.0));
      CHECK(near(blur.layer.cornerRadius, 20.0));
      CHECK(near(blur.nvTintOverlayView.frame.size.width, 240.0));
      CHECK(near(blur.nvTintOverlayView.frame.size.height, 110.0));
      CHECK(!blur.nvHasTint);

      [rootView layoutSubtreeIfNeeded];
      NSBitmapImageRep *repZeroTint = render_offscreen(rootView);
      NSColor *zeroTintInside = [[repZeroTint colorAtX:60 y:60] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      NSColor *zeroTintChild = [[repZeroTint colorAtX:140 y:60] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      CHECK(zeroTintInside != nil && zeroTintInside.alphaComponent > 0.90);
      CHECK(zeroTintChild != nil && zeroTintChild.greenComponent > 0.70 && zeroTintChild.redComponent < 0.30);

      // 3b. Semi-transparent blue tint (alpha=0x80 = 50%: r=20, g=60, b=240, a=128 -> 0x80F03C14)
      //     plus protruding yellow CSS outline (width=4, offset=6, r=240, g=240, b=20 -> 0xFF14F0F0)
      //     with clips_children=false: blur rounds via maskImage without forcing layer.masksToBounds,
      //     so the protruding outline renders unclipped outside blur bounds!
      CHECK(w.set(kBlur, NV_TABLE_BLUR_SURFACE_DESC, NV_TABLE_BLUR_SURFACE_TINT, 0x80F03C14u));
      CHECK(w.set_f32(kBlur, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OUTLINE_WIDTH, 4.0f));
      CHECK(w.set_f32(kBlur, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OUTLINE_OFFSET, 6.0f));
      CHECK(w.set(kBlur, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OUTLINE_COLOR, 0xFF14F0F0u));
      CHECK([host submitNv02Frame:data_from_span(w.finish(rev++))]);
      CHECK(blur.nvHasTint && blur.nvTintRgba == 0x80F03C14u);
      CGColorRef semiTintCg = blur.nvTintOverlayView.layer.backgroundColor;
      CHECK(semiTintCg != nullptr && std::fabs(CGColorGetAlpha(semiTintCg) - (128.0 / 255.0)) < 0.02);

      NSBitmapImageRep *repSemiTint = render_offscreen(rootView);
      NSColor *insideSemi = [[repSemiTint colorAtX:60 y:60] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      NSColor *outsideBlur = [[repSemiTint colorAtX:5 y:5] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      NSColor *insideChild = [[repSemiTint colorAtX:140 y:60] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      // Top-left corner pixel (21, 21) lies inside blur bounds (20,20,240,110) but outside the
      // r=20 rounded corner circle (distance from (40,40) is ~26.9 > 20): must show red backdrop.
      NSColor *clippedCorner = [[repSemiTint colorAtX:21 y:21] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      // Protruding yellow outline sits 6..10pt outside top edge y=20 -> y=12 at x=120.
      NSColor *outlinePx = [[repSemiTint colorAtX:120 y:12] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      CHECK(near(blur.nvBlurCornerRadius, 20.0));
      CHECK(!blur.layer.masksToBounds);
      CHECK(blur.maskImage != nil);
      CHECK(near(blur.nvTintOverlayView.layer.cornerRadius, 20.0));
      CHECK(blur.nvTintOverlayView.layer.masksToBounds);
      CHECK(insideSemi != nil && insideSemi.blueComponent > zeroTintInside.blueComponent + 0.15);
      CHECK(insideSemi.blueComponent < 0.95);  // semi-transparent blend, not opaque solid fill
      CHECK(outsideBlur != nil && outsideBlur.redComponent > 0.70 && outsideBlur.blueComponent < 0.30);
      CHECK(clippedCorner != nil && clippedCorner.redComponent > 0.70 && clippedCorner.blueComponent < 0.30);
      CHECK(outlinePx != nil && outlinePx.redComponent > 0.75 && outlinePx.greenComponent > 0.75 && outlinePx.blueComponent < 0.30);
      CHECK(insideChild != nil && insideChild.greenComponent > 0.70 && insideChild.redComponent < 0.30);

      // 3b2. Shrinking layout bounds clamps nvBlurCornerRadius synchronously via -setFrameSize: without manual layout.
      set_box(w, kBlur, 20.0f, 20.0f, 20.0f, 20.0f);
      CHECK([host submitNv02Frame:data_from_span(w.finish(rev++))]);
      CHECK(near(blur.frame.size.width, 20.0) && near(blur.frame.size.height, 20.0));
      CHECK(near(blur.nvBlurCornerRadius, 10.0));
      CHECK(near(blur.nvTintOverlayView.frame.size.width, 20.0));

      // Zero bounds + huge border-radius must clamp to 0 and release maskImage (no OOM).
      set_box(w, kBlur, 20.0f, 20.0f, 0.0f, 0.0f);
      CHECK(w.set_f32(kBlur, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 9999.0f));
      CHECK([host submitNv02Frame:data_from_span(w.finish(rev++))]);
      CHECK(near(blur.nvBlurCornerRadius, 0.0));
      CHECK(blur.maskImage == nil);

      // Restore box and clear outline; test fractional 0 < r < 1, then r = 0 restore.
      set_box(w, kBlur, 20.0f, 20.0f, 240.0f, 110.0f);
      CHECK(w.set_f32(kBlur, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OUTLINE_WIDTH, 0.0f));
      CHECK(w.set_f32(kBlur, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 0.5f));
      CHECK([host submitNv02Frame:data_from_span(w.finish(rev++))]);
      CHECK(near(blur.nvBlurCornerRadius, 0.5));
      CHECK(blur.maskImage != nil && near(blur.maskImage.size.width, 3.0));

      // 3c. Clearing border_radius to 0 removes the corner clip so (21, 21) renders tinted blur.
      CHECK(w.set_f32(kBlur, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 0.0f));
      CHECK([host submitNv02Frame:data_from_span(w.finish(rev++))]);
      CHECK(near(blur.nvBlurCornerRadius, 0.0));
      CHECK(blur.maskImage == nil);
      CHECK(!blur.layer.masksToBounds);
      CHECK(!blur.nvTintOverlayView.layer.masksToBounds);
      NSBitmapImageRep *repSquare = render_offscreen(rootView);
      NSColor *squareCorner = [[repSquare colorAtX:21 y:21] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      CHECK(squareCorner != nil && squareCorner.blueComponent > zeroTintInside.blueComponent + 0.15);

      // 4. Hidden visibility drops alpha to 0 so the red backdrop shows through cleanly.
      CHECK(w.set(kBlur, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_VISIBILITY, NV_VISIBILITY_HIDDEN));
      CHECK([host submitNv02Frame:data_from_span(w.finish(rev++))]);
      CHECK(std::fabs(static_cast<float>(blur.alphaValue)) < 1e-6f);
      NSBitmapImageRep *repHidden = render_offscreen(rootView);
      NSColor *revealed = [[repHidden colorAtX:60 y:60] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      CHECK(revealed != nil && revealed.redComponent > 0.70 && revealed.blueComponent < 0.30);

      // 5. Clean node removal and session teardown leave zero dangling views or retain cycles.
      w.set_children(kRoot, std::array<uint32_t, 1>{kBackdrop});
      w.remove(kChild);
      w.remove(kBlur);
      CHECK([host submitNv02Frame:data_from_span(w.finish(rev++))]);
      CHECK([host nativeViewForNodeId:kBlur] == nil);
      CHECK(blur.superview == nil);

      [rootView teardownNvSession];
      window.contentView = nil;
    }

    CHECK(weakBlur == nil);
  }
  return g_failures == 0 ? 0 : 1;
}
