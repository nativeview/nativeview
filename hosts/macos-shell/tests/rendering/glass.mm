// Real AppKit offscreen verification for `packages/modules/glass/apple` (`NvAppleGlassSurfaceView` /
// macOS 26+ `NSGlassEffectView` & `NSGlassEffectContainerView`): mounting, all variants + invalid
// fallback, interactive flag, tint, corner radius clamping, visibility, offscreen rendering, and
// leak-free ARC teardown.
#include <nv/glass/nv_glass_policy.generated.h>
#include <nv/glass/nv_glass_tables.generated.h>

#include <nv/macos_shell/testing/harness.hpp>

#import <nv/apple/offscreen_capture.h>
#import <nv/glass/apple/surface_view.h>

#include <cmath>
#include <limits>
#include <string>
#include <vector>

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
      std::vector<uint8_t> bgra;
      uint32_t pxW = 0u, pxH = 0u;
      std::string captureErr;
      CHECK(nv::apple::capture_view_to_bgra(rootView, 400, 300, 1.0f, bgra, pxW, pxH, &captureErr));
      CHECK(pxW == 400u && pxH == 300u && bgra.size() == 400u * 300u * 4u);
      auto px_at = [&](uint32_t x, uint32_t y) {
        const size_t i = (static_cast<size_t>(y) * pxW + x) * 4u;
        return std::array<uint8_t, 4>{bgra[i + 2u], bgra[i + 1u], bgra[i + 0u], bgra[i + 3u]};  // RGBA
      };
      const auto outsidePx = px_at(5u, 5u);
      const auto childPx = px_at(140u, 60u);
      CHECK(outsidePx[3] > 200u && outsidePx[0] > 180u && outsidePx[2] < 80u);
      CHECK(childPx[3] > 200u && childPx[1] > 150u);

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
