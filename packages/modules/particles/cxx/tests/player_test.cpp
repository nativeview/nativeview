#include <nv/particles/player.hpp>

#include <cassert>
#include <cmath>
#include <cstdio>

using namespace nv::particles_cxx;

int main() {
  // 1. Presets use single-source policy palettes.
  const ParticleConfig confetti = ParticleConfig::confetti(0);
  assert(confetti.shape == ParticleShape::Confetti);
  assert(confetti.emitter_shape == EmitterShape::Line);
  assert(confetti.count == 72u);
  assert(confetti.palette[0].packed == static_cast<uint32_t>(NV_PARTICLES_CONFETTI_PALETTE_RGBA[0]));

  const ParticleConfig sparkles = ParticleConfig::sparkles(0);
  assert(sparkles.shape == ParticleShape::Sparkle);
  assert(sparkles.palette[0].packed == static_cast<uint32_t>(NV_PARTICLES_SPARKLE_PALETTE_RGBA[0]));

  const ParticleConfig coins = ParticleConfig::coin_burst(0);
  assert(coins.shape == ParticleShape::Circle);
  assert(coins.palette[0].packed == static_cast<uint32_t>(NV_PARTICLES_COIN_PALETTE_RGBA[0]));

  // 2. Standalone ParticlesPlayer: idle at rest, bursts deterministically, fires on_burst_complete.
  ParticleConfig short_burst = ParticleConfig::confetti(0);
  short_burst.count = 48u;
  short_burst.lifetime_s = 0.35f;

  ParticlesPlayer player_a(short_burst, 42u);
  ParticlesPlayer player_b(short_burst, 42u);
  int completed = 0;
  player_a.set_on_burst_complete([&]() { completed += 1; });

  assert(!player_a.is_active());
  assert(player_a.active_count() == 0u);

  const uint32_t seq_a = player_a.fire_burst(320.0f, 240.0f);
  const uint32_t seq_b = player_b.fire_burst(320.0f, 240.0f);
  assert(seq_a == 1u && seq_b == 1u);
  assert(player_a.is_active());
  assert(player_a.active_count() == 48u);

  for (int i = 0; i < 6; ++i) {
    assert(player_a.step(1.0f / 60.0f, 320.0f, 240.0f));
    assert(player_b.step(1.0f / 60.0f, 320.0f, 240.0f));
  }
  assert(player_a.active_count() == player_b.active_count());
  assert(std::fabs(player_a.particles()[0].x - player_b.particles()[0].x) < 1e-5f);
  assert(std::fabs(player_a.particles()[0].y - player_b.particles()[0].y) < 1e-5f);

  // Step well past lifetime (0.35s * 1.28 = 0.448s) -> 0 Hz idle + completion callback.
  bool still_active = true;
  for (int i = 0; i < 60; ++i) {
    still_active = player_a.step(1.0f / 60.0f, 320.0f, 240.0f);
    if (!still_active) break;
  }
  assert(!still_active);
  assert(!player_a.is_active());
  assert(player_a.active_count() == 0u);
  assert(completed == 1);

  // 3. Reduced motion caps burst count and emits stationary sparkles.
  ParticleConfig reduced = ParticleConfig::confetti(0);
  reduced.count = 120u;
  reduced.flags |= static_cast<uint8_t>(NV_PARTICLES_FLAG_REDUCED_MOTION);
  ParticlesPlayer rm_player(reduced, 7u);
  rm_player.fire_burst(300.0f, 200.0f);
  assert(rm_player.active_count() == NV_PARTICLES_REDUCED_MOTION_MAX_COUNT);
  assert(rm_player.particles()[0].shape == ParticleShape::Sparkle);
  const float x0 = rm_player.particles()[0].x;
  const float y0 = rm_player.particles()[0].y;
  rm_player.step(0.016f, 300.0f, 200.0f);
  assert(rm_player.particles()[0].x == x0);
  assert(rm_player.particles()[0].y == y0);

  std::puts("nv_particles_cxx player_test: OK");
  return 0;
}
