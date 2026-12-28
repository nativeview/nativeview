// Real AppKit verification for `packages/modules/lottie/apple` (`NvAppleLottieView` /
// CoreGraphics `CGContext` + `CVDisplayLink`): mounting, 0%/50%/100% scrub producing distinct
// CoreGraphics bitmaps with 0 Hz idle, free-running playback + Once completion callback returning
// to 0 Hz idle, Reduced Motion poster frame, and leak-free ARC teardown.
#include <nv/lottie/nv_lottie_format_policy.generated.h>
#include <nv/lottie/nv_lottie_policy.generated.h>
#include <nv/lottie/nv_lottie_tables.generated.h>

#include <nv/macos_shell/testing/harness.hpp>

#import <nv/lottie/apple/player_view.h>

#include <array>
#include <cmath>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

namespace {

constexpr uint32_t kRoot = 1u;
constexpr uint32_t kLottie = 2u;
constexpr uint32_t kAssetResId = 1u;

uint32_t f32_bits(float v) noexcept {
  uint32_t bits = 0;
  std::memcpy(&bits, &v, sizeof(bits));
  return bits;
}

constexpr uint32_t pack_rgba(uint8_t r, uint8_t g, uint8_t b, uint8_t a) noexcept {
  return uint32_t{r} | (uint32_t{g} << 8u) | (uint32_t{b} << 16u) | (uint32_t{a} << 24u);
}

NSData *data_from_span(std::span<const uint8_t> s) {
  return [NSData dataWithBytes:s.data() length:s.size()];
}

std::vector<uint8_t> build_trim_check_asset_bytes() {
  const std::vector<float> floats = {
      0.29f, 0.87f, 0.50f,  // track 0: emerald color
      14.0f,                // track 1: stroke width
      0.0f,  100.0f,        // track 2: trim end 0 -> 100
      // Path kf 0: 3 checkmark vertices (6 floats each)
      32.0f, 84.0f, 0.0f, 0.0f, 0.0f, 0.0f,
      64.0f, 118.0f, 0.0f, 0.0f, 0.0f, 0.0f,
      128.0f, 44.0f, 0.0f, 0.0f, 0.0f, 0.0f,
  };
  const uint32_t none = NV_LOTTIE_NONE_INDEX;
  std::vector<uint32_t> w = {
      // Header (20 words — NVLT v2)
      NV_LOTTIE_ASSET_MAGIC, NV_LOTTIE_ASSET_VERSION, 0xCAFEBABEu, 1u,
      f32_bits(160.0f), f32_bits(160.0f), f32_bits(60.0f), f32_bits(0.0f), f32_bits(60.0f),
      1u, 5u, 3u, 2u, 1u, static_cast<uint32_t>(floats.size()), 1u,
      0u, 0u, 0u, 0u,
      // Comp 0 (2 words)
      0u, 1u,
      // Layer 0 (18 words)
      NV_LOTTIE_LAYER_SHAPE, none,
      f32_bits(0.0f), f32_bits(60.0f), f32_bits(0.0f),
      none, none, none, none, none,
      0u, 5u, 0u, 0u, f32_bits(1.0f), 0u, 0u, none,
      // Shape 0: GroupStart (12 words)
      NV_LOTTIE_SHAPE_GROUP_START, none, none, none, none, none, none, none, 3u, 0u, 0u, 0u,
      // Shape 1: Path
      NV_LOTTIE_SHAPE_PATH, none, none, none, none, none, none, none, 0u, 1u, 0u, 0u,
      // Shape 2: Stroke (round cap=1, round join=1, miter=4.0)
      NV_LOTTIE_SHAPE_STROKE, 0u, none, 1u, none, none, none, none, 0u, 0u, (40u << 8u) | (1u << 4u) | 1u, 0u,
      // Shape 3: Trim (end = track 2, mode = 1)
      NV_LOTTIE_SHAPE_TRIM, none, 2u, none, none, none, none, none, 0u, 0u, 1u, 0u,
      // Shape 4: GroupEnd
      NV_LOTTIE_SHAPE_GROUP_END, none, none, none, none, none, none, none, 0u, 0u, 0u, 0u,
      // Tracks (3 * 4 words)
      3u, 0u, 0u, none,
      1u, 3u, 0u, none,
      1u, 0u, 2u, none,
      // Keyframes (2 * 8 words)
      f32_bits(0.0f), 4u, f32_bits(0.0f), f32_bits(0.0f), f32_bits(1.0f), f32_bits(1.0f), 0u, 0u,
      f32_bits(60.0f), 5u, f32_bits(0.0f), f32_bits(0.0f), f32_bits(1.0f), f32_bits(1.0f), 0u, 0u,
      // PathKeyframes (1 * 8 words)
      f32_bits(0.0f), 3u, 6u, f32_bits(0.0f), f32_bits(0.0f), f32_bits(1.0f), f32_bits(1.0f), 0u,
  };
  for (float f : floats) w.push_back(f32_bits(f));
  std::vector<uint8_t> out(w.size() * 4u);
  std::memcpy(out.data(), w.data(), out.size());
  return out;
}

size_t capture_and_count_green_pixels(NSView *rootView, const char *dir, const char *name) {
  NSBitmapImageRep *rep = [rootView bitmapImageRepForCachingDisplayInRect:rootView.bounds];
  [rootView cacheDisplayInRect:rootView.bounds toBitmapImageRep:rep];
  if (!rep) return 0;
  if (dir && *dir && name) {
    NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
    NSString *full = [NSString stringWithFormat:@"%s/%s", dir, name];
    [png writeToFile:full atomically:YES];
  }
  const NSInteger w = rep.pixelsWide;
  const NSInteger h = rep.pixelsHigh;
  size_t green = 0;
  for (NSInteger y = 0; y < h; ++y) {
    for (NSInteger x = 0; x < w; ++x) {
      NSColor *c = [[rep colorAtX:x y:y] colorUsingColorSpace:[NSColorSpace sRGBColorSpace]];
      if (c && c.greenComponent > 0.5 && c.greenComponent > c.blueComponent + 0.15) {
        green++;
      }
    }
  }
  return green;
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
    __weak NvAppleLottieView *weakLottie = nil;
    const char *shotDir = std::getenv("NV_MACOS_LOTTIE_SHOT_DIR");

    @autoreleasepool {
      RCTNvMacComponentView *rootView = make_view();
      [rootView registerTablePlugin:nv::lottie::apple::make_lottie_table_plugin()];
      NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(120, 120, 200, 200)
                                                     styleMask:NSWindowStyleMaskTitled
                                                       backing:NSBackingStoreBuffered
                                                         defer:NO];
      window.contentView = rootView;
      [window orderFrontRegardless];
      NvAppleComponentHost *host = rootView.nvHost;
      [host updateSurfaceWidth:200.0f height:200.0f scaleFactor:1.0f];

      const std::vector<uint8_t> assetBytes = build_trim_check_asset_bytes();
      nv::host::Nv02Writer w;
      w.create(kRoot);
      w.create(kLottie);
      w.set_children(kRoot, std::array<uint32_t, 1>{kLottie});
      w.define_resource(kAssetResId, nv::host::Key64{NV_TABLE_LOTTIE_ASSET_RESOURCE_KIND}, assetBytes);

      CHECK(w.set(kRoot, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(200.0f)));
      CHECK(w.set(kRoot, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(200.0f)));
      CHECK(w.set(kRoot, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, pack_rgba(15, 23, 42, 255)));

      CHECK(w.set(kLottie, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE));
      CHECK(w.set(kLottie, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, nv::host::length_points(20.0f)));
      CHECK(w.set(kLottie, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, nv::host::length_points(20.0f)));
      CHECK(w.set(kLottie, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(160.0f)));
      CHECK(w.set(kLottie, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(160.0f)));

      // 1. Scrub 0%, 50%, 100% -> verify distinct rendered green pixel counts and 0 Hz idle!
      CHECK(w.set(kLottie, NV_TABLE_LOTTIE_DESC, NV_TABLE_LOTTIE_ASSET, kAssetResId));
      CHECK(w.set(kLottie, NV_TABLE_LOTTIE_DESC, NV_TABLE_LOTTIE_PLAYING, 0u));
      CHECK(w.set(kLottie, NV_TABLE_LOTTIE_DESC, NV_TABLE_LOTTIE_LOOP_MODE, NV_LOTTIE_LOOP_MODE_ONCE));
      CHECK(w.set(kLottie, NV_TABLE_LOTTIE_DESC, NV_TABLE_LOTTIE_FIT, NV_LOTTIE_FIT_CONTAIN));
      CHECK(w.set_f32(kLottie, NV_TABLE_LOTTIE_DESC, NV_TABLE_LOTTIE_SPEED, 1.0f));
      CHECK(w.set_f32(kLottie, NV_TABLE_LOTTIE_DESC, NV_TABLE_LOTTIE_PROGRESS, 0.0f));
      CHECK(w.set_f32(kLottie, NV_TABLE_LOTTIE_DESC, NV_TABLE_LOTTIE_REDUCED_MOTION_FRAME, 60.0f));
      CHECK([host submitNv02Frame:data_from_span(w.finish(1u))]);
      [rootView layoutSubtreeIfNeeded];

      NSView *lv = [host nativeViewForNodeId:kLottie];
      CHECK(lv != nil);
      CHECK([lv isKindOfClass:[NvAppleLottieView class]]);
      NvAppleLottieView *lottieView = (NvAppleLottieView *)lv;
      weakLottie = lottieView;
      CHECK(!lottieView.nvDisplayLinkActive);
      const size_t px0 = capture_and_count_green_pixels(rootView, shotDir, "macos-lottie-00.png");

      CHECK(w.set_f32(kLottie, NV_TABLE_LOTTIE_DESC, NV_TABLE_LOTTIE_PROGRESS, 0.5f));
      CHECK([host submitNv02Frame:data_from_span(w.finish(2u))]);
      CHECK(!lottieView.nvDisplayLinkActive);
      const size_t px50 = capture_and_count_green_pixels(rootView, shotDir, "macos-lottie-50.png");

      CHECK(w.set_f32(kLottie, NV_TABLE_LOTTIE_DESC, NV_TABLE_LOTTIE_PROGRESS, 1.0f));
      CHECK([host submitNv02Frame:data_from_span(w.finish(3u))]);
      CHECK(!lottieView.nvDisplayLinkActive);
      const size_t px100 = capture_and_count_green_pixels(rootView, shotDir, "macos-lottie-100.png");

      CHECK(px50 > px0 + 150u);
      CHECK(px100 > px50 + 150u);

      // 2. Reduced Motion snaps cleanly to poster frame (f60) and stays 0 Hz idle.
      CHECK(w.set_f32(kLottie, NV_TABLE_LOTTIE_DESC, NV_TABLE_LOTTIE_PROGRESS, -1.0f));
      CHECK(w.set(kLottie, NV_TABLE_LOTTIE_DESC, NV_TABLE_LOTTIE_PLAYING, 1u));
      CHECK(w.set(kLottie, NV_TABLE_LOTTIE_DESC, NV_TABLE_LOTTIE_LOTTIE_FLAGS, NV_LOTTIE_FLAG_REDUCED_MOTION));
      CHECK([host submitNv02Frame:data_from_span(w.finish(4u))]);
      CHECK(!lottieView.nvDisplayLinkActive);
      CHECK(lottieView.nvUsingReducedMotion);
      CHECK(std::fabs(lottieView.nvCurrentFrame - 60.0f) < 0.05f);

      // 3. Active Once playback activates ticks, completes via step, and returns to 0 Hz idle.
      CHECK(w.set(kLottie, NV_TABLE_LOTTIE_DESC, NV_TABLE_LOTTIE_LOTTIE_FLAGS, 0u));
      CHECK(w.set(kLottie, NV_TABLE_LOTTIE_DESC, NV_TABLE_LOTTIE_PLAY_SEQ, 1u));
      CHECK([host submitNv02Frame:data_from_span(w.finish(5u))]);
      CHECK(lottieView.nvDisplayLinkActive);
      for (int i = 0; i < 30; ++i) {
        [lottieView stepForTestingDeltaSeconds:0.05f];
      }
      CHECK(!lottieView.nvDisplayLinkActive);
      CHECK(std::fabs(lottieView.nvCurrentFrame - 60.0f) < 0.05f);

      [rootView teardownNvSession];
      window.contentView = nil;
    }
    CHECK(weakLottie == nil);
  }
  return g_failures == 0 ? 0 : 1;
}
