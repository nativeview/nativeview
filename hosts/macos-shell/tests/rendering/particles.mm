// Real AppKit verification for `packages/modules/particles/apple` (`NvAppleParticlesView` /
// native `CAEmitterLayer` + `CAEmitterCell`): mounting, multi-color cells, one-shot burst pulse,
// hit-test pass-through to a control underneath, reduced-motion stationary sparkles, stream mode,
// and leak-free ARC teardown.
#include <nv/particles/nv_particles_policy.generated.h>
#include <nv/particles/nv_particles_tables.generated.h>

#include <nv/macos_shell/testing/harness.hpp>

#import <nv/particles/apple/emitter_view.h>

#include <array>
#include <cstdlib>

namespace {

constexpr uint32_t kRoot = 1u;
constexpr uint32_t kUnderneath = 2u;
constexpr uint32_t kParticles = 3u;

constexpr uint32_t pack_rgba(uint8_t r, uint8_t g, uint8_t b, uint8_t a) noexcept {
  return uint32_t{r} | (uint32_t{g} << 8u) | (uint32_t{b} << 16u) | (uint32_t{a} << 24u);
}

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

void save_shot(NSWindow *, NSView *rootView, const char *path) {
  if (!path || !*path) return;
  NSBitmapImageRep *rep = [rootView bitmapImageRepForCachingDisplayInRect:rootView.bounds];
  [rootView cacheDisplayInRect:rootView.bounds toBitmapImageRep:rep];
  if (rep) {
    NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
    [png writeToFile:[NSString stringWithUTF8String:path] atomically:YES];
  }
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
    __weak NvAppleParticlesView *weakParticles = nil;

    @autoreleasepool {
      RCTNvMacComponentView *rootView = make_view();
      [rootView registerTablePlugin:nv::particles::apple::make_particles_table_plugin()];
      NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(120, 120, 400, 260)
                                                     styleMask:NSWindowStyleMaskTitled
                                                       backing:NSBackingStoreBuffered
                                                         defer:NO];
      window.contentView = rootView;
      [window orderFrontRegardless];
      NvAppleComponentHost *host = rootView.nvHost;
      [host updateSurfaceWidth:400.0f height:260.0f scaleFactor:1.0f];

      nv::host::Nv02Writer w;
      w.create(kRoot);
      w.create(kUnderneath);
      w.create(kParticles);
      w.set_children(kRoot, std::array<uint32_t, 2>{kUnderneath, kParticles});

      CHECK(w.set(kRoot, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(400.0f)));
      CHECK(w.set(kRoot, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(260.0f)));
      CHECK(w.set(kRoot, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, pack_rgba(15, 23, 42, 255)));

      set_box(w, kUnderneath, 100.0f, 100.0f, 200.0f, 52.0f);
      CHECK(w.set(kUnderneath, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, pack_rgba(30, 58, 138, 255)));
      CHECK(w.set_f32(kUnderneath, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 10.0f));

      set_box(w, kParticles, 0.0f, 0.0f, 400.0f, 260.0f);
      CHECK(w.set(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_SHAPE, NV_PARTICLE_SHAPE_CONFETTI));
      CHECK(w.set(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_EMITTER_SHAPE, NV_EMITTER_SHAPE_LINE));
      CHECK(w.set(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_MODE, NV_EMISSION_MODE_BURST));
      CHECK(w.set(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_BURST_SEQ, 1u));
      CHECK(w.set(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_COUNT, 84u));
      CHECK(w.set(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_LIFETIME_MS, 1800u));
      CHECK(w.set_f32(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_VELOCITY, 260.0f));
      CHECK(w.set_f32(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_SPREAD_DEG, 80.0f));
      CHECK(w.set_f32(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_DIRECTION_DEG, -90.0f));
      CHECK(w.set_f32(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_GRAVITY, 420.0f));
      CHECK(w.set_f32(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_SPIN_SPEED, 180.0f));
      CHECK(w.set_f32(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_SCALE, 1.0f));
      CHECK(w.set_f32(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_ORIGIN_X, 0.5f));
      CHECK(w.set_f32(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_ORIGIN_Y, 0.35f));
      CHECK(w.set(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_PALETTE_LEN, 6u));
      CHECK(w.set(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_COLOR0, pack_rgba(244, 63, 94, 255)));
      CHECK(w.set(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_COLOR1, pack_rgba(251, 191, 36, 255)));
      CHECK(w.set(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_COLOR2, pack_rgba(16, 185, 129, 255)));
      CHECK(w.set(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_COLOR3, pack_rgba(56, 189, 248, 255)));
      CHECK(w.set(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_COLOR4, pack_rgba(168, 85, 247, 255)));
      CHECK(w.set(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_COLOR5, pack_rgba(249, 115, 22, 255)));

      CHECK([host submitNv02Frame:data_from_span(w.finish(1u))]);
      [rootView layoutSubtreeIfNeeded];

      NSView *pv = [host nativeViewForNodeId:kParticles];
      CHECK(pv != nil);
      CHECK([pv isKindOfClass:[NvAppleParticlesView class]]);
      NvAppleParticlesView *particlesView = (NvAppleParticlesView *)pv;
      weakParticles = particlesView;

      // Verify native CAEmitterLayer configuration & hit-test pass-through.
      CHECK(particlesView.nvEmitterLayer != nil);
      CHECK(particlesView.nvLastBurstSeq == 1u);
      CHECK(particlesView.nvActiveCellCount == 6u);
      CHECK(particlesView.nvEffectiveBirthRate > 0.0f);
      CHECK([particlesView hitTest:NSMakePoint(200, 126)] == nil);

      // Verify hitTest on rootView reaches the view underneath the particle overlay.
      NSView *hit = [rootView hitTest:NSMakePoint(200, 126)];
      CHECK(hit != particlesView);

      // Pump runloop briefly so CoreAnimation emits & renders visible burst particles.
      [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.22]];
      save_shot(window, rootView, std::getenv("NV_MACOS_PARTICLES_SHOT"));

      // Verify burst pulse automatically stopped emission (birthRate -> 0) after 60ms pulse.
      CHECK(particlesView.nvEmitterLayer.birthRate == 0.0f);

      // Verify reduced-motion mode sets low velocity and caps cells cleanly.
      CHECK(w.set(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_PARTICLE_FLAGS, NV_PARTICLES_FLAG_REDUCED_MOTION));
      CHECK(w.set(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_BURST_SEQ, 2u));
      CHECK([host submitNv02Frame:data_from_span(w.finish(2u))]);
      CHECK(particlesView.nvLastBurstSeq == 2u);
      for (CAEmitterCell *cell in particlesView.nvEmitterLayer.emitterCells) {
        CHECK(cell.velocity <= 1.0f);
      }

      // Verify stream mode keeps birthRate active until paused.
      CHECK(w.set(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_PARTICLE_FLAGS, 0u));
      CHECK(w.set(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_MODE, NV_EMISSION_MODE_STREAM));
      CHECK(w.set_f32(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_BIRTH_RATE, 24.0f));
      CHECK([host submitNv02Frame:data_from_span(w.finish(3u))]);
      CHECK(particlesView.nvEmitterLayer.birthRate > 0.0f);

      CHECK(w.set(kParticles, NV_TABLE_PARTICLES_DESC, NV_TABLE_PARTICLES_PARTICLE_FLAGS, NV_PARTICLES_FLAG_PAUSED));
      CHECK([host submitNv02Frame:data_from_span(w.finish(4u))]);
      CHECK(particlesView.nvEmitterLayer.birthRate == 0.0f);

      [rootView teardownNvSession];
      window.contentView = nil;
    }
    CHECK(weakParticles == nil);
  }
  return g_failures == 0 ? 0 : 1;
}
