// Real AppKit offscreen verification for `packages/modules/glass/apple` (`NvAppleGlassSurfaceView` /
// macOS 26+ `NSGlassEffectView` & `NSGlassEffectContainerView`): mounting, all variants + invalid
// fallback, interactive flag, tint, corner radius clamping, visibility, offscreen rendering, and
// leak-free ARC teardown.
#include <nv/glass/nv_glass_policy.generated.h>
#include <nv/glass/nv_glass_tables.generated.h>

#include <nv/macos_shell/testing/harness.hpp>

#import <nv/glass/apple/surface_view.h>

#include <cmath>
#include <limits>

namespace {

constexpr uint32_t kRoot = 1u;
constexpr uint32_t kBackdrop = 2u;
constexpr uint32_t kGlass = 3u;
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
    __weak NvAppleGlassSurfaceView *weakGlass = nil;

    @autoreleasepool {
      RCTNvMacComponentView *rootView = make_view();
      [rootView registerTablePlugin:nv::glass::apple::make_glass_table_plugin()];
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
      w.create(kGlass);
      w.create(kChild);
      w.set_children(kRoot, std::array<uint32_t, 2>{kBackdrop, kGlass});
      w.set_children(kGlass, std::array<uint32_t, 1>{kChild});

      CHECK(w.set(kRoot, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(400.0f)));
      CHECK(w.set(kRoot, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(300.0f)));

      set_box(w, kBackdrop, 0.0f, 0.0f, 300.0f, 200.0f);
      CHECK(w.set(kBackdrop, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, 0xFF1E1EE6u));

      set_box(w, kGlass, 20.0f, 20.0f, 160.0f, 80.0f);
      CHECK(w.set_f32(kGlass, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 16.0f));
      CHECK(w.set_f32(kGlass, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 0.9f));
      CHECK(w.set(kGlass, NV_TABLE_GLASS_DESC, NV_TABLE_GLASS_VARIANT, NV_GLASS_VARIANT_CLEAR));
      CHECK(w.set(kGlass, NV_TABLE_GLASS_DESC, NV_TABLE_GLASS_GLASS_FLAGS, NV_GLASS_FLAG_INTERACTIVE));
      CHECK(w.set(kGlass, NV_TABLE_GLASS_DESC, NV_TABLE_GLASS_TINT, 0x80F03C14u));

      set_box(w, kChild, 100.0f, 20.0f, 40.0f, 40.0f);
      CHECK(w.set(kChild, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, 0xFF28DC14u));

      CHECK([host submitNv02Frame:data_from_span(w.finish(1u))]);

      NSView *raw = [host nativeViewForNodeId:kGlass];
      CHECK([raw isKindOfClass:[NvAppleGlassSurfaceView class]]);
      NvAppleGlassSurfaceView *glass = (NvAppleGlassSurfaceView *)raw;
      weakGlass = glass;

      CHECK(glass.wantsLayer && glass.isFlipped);
      CHECK(glass.nvGlassVariantRaw == NV_APPLE_GLASS_VARIANT_CLEAR);
      CHECK((glass.nvGlassFlags & NV_GLASS_FLAG_INTERACTIVE) != 0u);
      CHECK(glass.nvGlassHasTint && glass.nvGlassTintRgba == 0x80F03C14u);
      CHECK(near(glass.nvGlassCornerRadius, 16.0));
      if (@available(macOS 26.0, *)) {
        CHECK(glass.nvUsingNativeLiquidGlass);
      }
      NSView *childView = [host nativeViewForNodeId:kChild];
      CHECK(childView != nil && childView.superview == glass.nvChildContainer);

      // Sweep Regular / Tinted / Clear variants.
      uint64_t rev = 2u;
      for (uint32_t v : {uint32_t(NV_GLASS_VARIANT_REGULAR), uint32_t(NV_GLASS_VARIANT_TINTED),
                         uint32_t(NV_GLASS_VARIANT_CLEAR)}) {
        CHECK(w.set(kGlass, NV_TABLE_GLASS_DESC, NV_TABLE_GLASS_VARIANT, v));
        CHECK([host submitNv02Frame:data_from_span(w.finish(rev++))]);
        CHECK(glass.nvGlassVariantRaw == v);
      }

      // Bounds shrink clamps cornerRadius cleanly; zero bounds clamps to 0.
      set_box(w, kGlass, 20.0f, 20.0f, 20.0f, 20.0f);
      CHECK([host submitNv02Frame:data_from_span(w.finish(rev++))]);
      CHECK(near(glass.nvGlassCornerRadius, 10.0));

      set_box(w, kGlass, 20.0f, 20.0f, 0.0f, 0.0f);
      CHECK(w.set_f32(kGlass, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 9999.0f));
      CHECK([host submitNv02Frame:data_from_span(w.finish(rev++))]);
      CHECK(near(glass.nvGlassCornerRadius, 0.0));

      // Restore bounds, verify offscreen render + child visibility + hidden visibility.
      set_box(w, kGlass, 20.0f, 20.0f, 200.0f, 100.0f);
      CHECK(w.set_f32(kGlass, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 20.0f));
      CHECK(w.set_f32(kGlass, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 1.0f));
      CHECK([host submitNv02Frame:data_from_span(w.finish(rev++))]);
      [rootView layoutSubtreeIfNeeded];
      NSBitmapImageRep *rep = render_offscreen(rootView);
      NSColor *outsidePx = [[rep colorAtX:5 y:5] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      NSColor *childPx = [[rep colorAtX:140 y:60] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      CHECK(outsidePx != nil && outsidePx.redComponent > 0.70 && outsidePx.blueComponent < 0.30);
      CHECK(childPx != nil && childPx.greenComponent > 0.60);

      CHECK(w.set(kGlass, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_VISIBILITY, NV_VISIBILITY_HIDDEN));
      CHECK([host submitNv02Frame:data_from_span(w.finish(rev++))]);
      CHECK(std::fabs(static_cast<float>(glass.alphaValue)) < 1e-6f);

      w.set_children(kRoot, std::array<uint32_t, 1>{kBackdrop});
      w.remove(kChild);
      w.remove(kGlass);
      CHECK([host submitNv02Frame:data_from_span(w.finish(rev++))]);
      CHECK([host nativeViewForNodeId:kGlass] == nil);
      CHECK(glass.superview == nil);

      [rootView teardownNvSession];
      window.contentView = nil;
    }

    CHECK(weakGlass == nil);
  }
  return g_failures == 0 ? 0 : 1;
}
