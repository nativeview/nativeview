// Shared C++20 `nv.particles` table decoder and zero-allocation deterministic fixed-capacity
// `ParticlePool` used by Windows Direct2D, GTK4, and Qt 6 leaves.
#pragma once

#include <nv/particles/nv_particles_policy.generated.h>
#include <nv/particles/nv_particles_tables.generated.h>
#include <nv/host/scene_reader.hpp>
#include <nv/host/table_reader.hpp>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstddef>
#include <cstdint>

namespace nv::particles_cxx {

constexpr float kPi = 3.14159265358979323846f;

[[nodiscard]] constexpr host::Rgba pack_rgba(uint8_t r, uint8_t g, uint8_t b, uint8_t a) noexcept {
  return host::Rgba{uint32_t{r} | (uint32_t{g} << 8u) | (uint32_t{b} << 16u) | (uint32_t{a} << 24u)};
}
constexpr float kTau = 6.28318530717958647692f;

enum class ParticleShape : uint8_t {
  Confetti = NV_PARTICLE_SHAPE_CONFETTI,
  Circle = NV_PARTICLE_SHAPE_CIRCLE,
  Star = NV_PARTICLE_SHAPE_STAR,
  Sparkle = NV_PARTICLE_SHAPE_SPARKLE,
  Ring = NV_PARTICLE_SHAPE_RING,
};

enum class EmitterShape : uint8_t {
  Point = NV_EMITTER_SHAPE_POINT,
  Line = NV_EMITTER_SHAPE_LINE,
  Rect = NV_EMITTER_SHAPE_RECT,
  Circle = NV_EMITTER_SHAPE_CIRCLE,
};

enum class EmissionMode : uint8_t {
  Burst = NV_EMISSION_MODE_BURST,
  Stream = NV_EMISSION_MODE_STREAM,
};

enum class ParticlePreset : uint8_t {
  Confetti = 0,
  Sparkles = 1,
  CelebrationBurst = 2,
  CoinBurst = 3,
};

[[nodiscard]] inline std::array<host::Rgba, NV_PARTICLES_MAX_PALETTE_COLORS> palette_from_policy(
    const uint64_t (&raw)[NV_PARTICLES_MAX_PALETTE_COLORS]) noexcept {
  std::array<host::Rgba, NV_PARTICLES_MAX_PALETTE_COLORS> out{};
  for (size_t i = 0; i < NV_PARTICLES_MAX_PALETTE_COLORS; ++i) {
    out[i] = host::Rgba{static_cast<uint32_t>(raw[i])};
  }
  return out;
}

[[nodiscard]] inline std::array<host::Rgba, NV_PARTICLES_MAX_PALETTE_COLORS> confetti_palette() noexcept {
  return palette_from_policy(NV_PARTICLES_CONFETTI_PALETTE_RGBA);
}

[[nodiscard]] inline std::array<host::Rgba, NV_PARTICLES_MAX_PALETTE_COLORS> sparkle_palette() noexcept {
  return palette_from_policy(NV_PARTICLES_SPARKLE_PALETTE_RGBA);
}

[[nodiscard]] inline std::array<host::Rgba, NV_PARTICLES_MAX_PALETTE_COLORS> coin_palette() noexcept {
  return palette_from_policy(NV_PARTICLES_COIN_PALETTE_RGBA);
}

struct ParticleConfig {
  ParticleShape shape = ParticleShape::Confetti;
  EmitterShape emitter_shape = EmitterShape::Point;
  EmissionMode mode = EmissionMode::Burst;
  uint8_t flags = 0u;
  uint32_t burst_seq = 0u;
  uint16_t count = static_cast<uint16_t>(NV_PARTICLES_DEFAULT_COUNT);
  float birth_rate = static_cast<float>(NV_PARTICLES_DEFAULT_BIRTH_RATE);
  float lifetime_s = static_cast<float>(NV_PARTICLES_DEFAULT_LIFETIME_MS) * 0.001f;
  float velocity = static_cast<float>(NV_PARTICLES_DEFAULT_VELOCITY_PX);
  float spread_rad = static_cast<float>(NV_PARTICLES_DEFAULT_SPREAD_DEG) * (kPi / 180.0f);
  float direction_rad = -90.0f * (kPi / 180.0f);
  float gravity = static_cast<float>(NV_PARTICLES_DEFAULT_GRAVITY_PX);
  float drag = static_cast<float>(NV_PARTICLES_DEFAULT_DRAG_PCT) / 100.0f;
  float spin_speed_rad = static_cast<float>(NV_PARTICLES_DEFAULT_SPIN_DEG) * (kPi / 180.0f);
  float scale = static_cast<float>(NV_PARTICLES_DEFAULT_SCALE_PCT) / 100.0f;
  float origin_x = 0.5f;
  float origin_y = 0.5f;
  uint8_t palette_len = static_cast<uint8_t>(NV_PARTICLES_MAX_PALETTE_COLORS);
  std::array<host::Rgba, NV_PARTICLES_MAX_PALETTE_COLORS> palette = confetti_palette();

  [[nodiscard]] static ParticleConfig confetti(uint32_t burst_seq = 0u) noexcept {
    ParticleConfig c{};
    c.shape = ParticleShape::Confetti;
    c.emitter_shape = EmitterShape::Line;
    c.mode = EmissionMode::Burst;
    c.burst_seq = burst_seq;
    c.count = 72u;
    c.birth_rate = 28.0f;
    c.lifetime_s = 1.7f;
    c.velocity = 380.0f;
    c.spread_rad = 72.0f * (kPi / 180.0f);
    c.direction_rad = -90.0f * (kPi / 180.0f);
    c.gravity = 460.0f;
    c.drag = 1.35f;
    c.spin_speed_rad = 300.0f * (kPi / 180.0f);
    c.scale = 1.05f;
    c.origin_x = 0.5f;
    c.origin_y = 0.72f;
    c.palette = confetti_palette();
    return c;
  }

  [[nodiscard]] static ParticleConfig sparkles(uint32_t burst_seq = 0u) noexcept {
    ParticleConfig c{};
    c.shape = ParticleShape::Sparkle;
    c.emitter_shape = EmitterShape::Circle;
    c.mode = EmissionMode::Burst;
    c.burst_seq = burst_seq;
    c.count = 48u;
    c.birth_rate = 20.0f;
    c.lifetime_s = 1.25f;
    c.velocity = 110.0f;
    c.spread_rad = 360.0f * (kPi / 180.0f);
    c.direction_rad = -90.0f * (kPi / 180.0f);
    c.gravity = -25.0f;
    c.drag = 1.8f;
    c.spin_speed_rad = 140.0f * (kPi / 180.0f);
    c.scale = 1.15f;
    c.origin_x = 0.5f;
    c.origin_y = 0.5f;
    c.palette = sparkle_palette();
    return c;
  }

  [[nodiscard]] static ParticleConfig celebration_burst(uint32_t burst_seq = 0u) noexcept {
    ParticleConfig c{};
    c.shape = ParticleShape::Star;
    c.emitter_shape = EmitterShape::Point;
    c.mode = EmissionMode::Burst;
    c.burst_seq = burst_seq;
    c.count = 96u;
    c.birth_rate = 36.0f;
    c.lifetime_s = 1.6f;
    c.velocity = 340.0f;
    c.spread_rad = 360.0f * (kPi / 180.0f);
    c.direction_rad = -90.0f * (kPi / 180.0f);
    c.gravity = 300.0f;
    c.drag = 1.1f;
    c.spin_speed_rad = 260.0f * (kPi / 180.0f);
    c.scale = 1.1f;
    c.origin_x = 0.5f;
    c.origin_y = 0.48f;
    c.palette = confetti_palette();
    return c;
  }

  [[nodiscard]] static ParticleConfig coin_burst(uint32_t burst_seq = 0u) noexcept {
    ParticleConfig c{};
    c.shape = ParticleShape::Circle;
    c.emitter_shape = EmitterShape::Point;
    c.mode = EmissionMode::Burst;
    c.burst_seq = burst_seq;
    c.count = 40u;
    c.birth_rate = 18.0f;
    c.lifetime_s = 1.45f;
    c.velocity = 420.0f;
    c.spread_rad = 56.0f * (kPi / 180.0f);
    c.direction_rad = -90.0f * (kPi / 180.0f);
    c.gravity = 680.0f;
    c.drag = 0.65f;
    c.spin_speed_rad = 220.0f * (kPi / 180.0f);
    c.scale = 1.15f;
    c.origin_x = 0.5f;
    c.origin_y = 0.75f;
    c.palette = coin_palette();
    return c;
  }

  [[nodiscard]] static ParticleConfig from_preset(ParticlePreset preset,
                                                  uint32_t burst_seq = 0u) noexcept {
    switch (preset) {
      case ParticlePreset::Confetti: return confetti(burst_seq);
      case ParticlePreset::Sparkles: return sparkles(burst_seq);
      case ParticlePreset::CelebrationBurst: return celebration_burst(burst_seq);
      case ParticlePreset::CoinBurst: return coin_burst(burst_seq);
    }
    return confetti(burst_seq);
  }

  [[nodiscard]] bool reduced_motion() const noexcept {
    return (flags & static_cast<uint8_t>(NV_PARTICLES_FLAG_REDUCED_MOTION)) != 0u;
  }
  [[nodiscard]] bool paused() const noexcept {
    return (flags & static_cast<uint8_t>(NV_PARTICLES_FLAG_PAUSED)) != 0u;
  }
  [[nodiscard]] bool clip_to_bounds() const noexcept {
    return (flags & static_cast<uint8_t>(NV_PARTICLES_FLAG_CLIP_TO_BOUNDS)) != 0u;
  }
};

[[nodiscard]] inline float clamp_finite(float v, float lo, float hi, float fallback) noexcept {
  if (!std::isfinite(v)) return fallback;
  return std::clamp(v, lo, hi);
}

[[nodiscard]] inline ParticleShape decode_shape(uint32_t raw) noexcept {
  switch (raw) {
    case NV_PARTICLE_SHAPE_CONFETTI: return ParticleShape::Confetti;
    case NV_PARTICLE_SHAPE_CIRCLE: return ParticleShape::Circle;
    case NV_PARTICLE_SHAPE_STAR: return ParticleShape::Star;
    case NV_PARTICLE_SHAPE_SPARKLE: return ParticleShape::Sparkle;
    case NV_PARTICLE_SHAPE_RING: return ParticleShape::Ring;
    default: return ParticleShape::Confetti;
  }
}

[[nodiscard]] inline EmitterShape decode_emitter_shape(uint32_t raw) noexcept {
  switch (raw) {
    case NV_EMITTER_SHAPE_POINT: return EmitterShape::Point;
    case NV_EMITTER_SHAPE_LINE: return EmitterShape::Line;
    case NV_EMITTER_SHAPE_RECT: return EmitterShape::Rect;
    case NV_EMITTER_SHAPE_CIRCLE: return EmitterShape::Circle;
    default: return EmitterShape::Point;
  }
}

[[nodiscard]] inline EmissionMode decode_mode(uint32_t raw) noexcept {
  return raw == NV_EMISSION_MODE_STREAM ? EmissionMode::Stream : EmissionMode::Burst;
}

[[nodiscard]] inline ParticleConfig decode_config(const host::TableReader& table, uint32_t row) noexcept {
  ParticleConfig cfg{};
  const auto bits = [&](host::FieldSpec f, uint32_t fallback = 0u) noexcept -> uint32_t {
    return table.bits(row, f).value_or(fallback);
  };
  const auto f32 = [&](host::FieldSpec f, float fallback) noexcept -> float {
    return table.f32(row, f).value_or(fallback);
  };
  cfg.shape = decode_shape(bits(NV_TABLE_PARTICLES_SHAPE));
  cfg.emitter_shape = decode_emitter_shape(bits(NV_TABLE_PARTICLES_EMITTER_SHAPE));
  cfg.mode = decode_mode(bits(NV_TABLE_PARTICLES_MODE));
  cfg.flags = static_cast<uint8_t>(bits(NV_TABLE_PARTICLES_PARTICLE_FLAGS));
  cfg.burst_seq = bits(NV_TABLE_PARTICLES_BURST_SEQ);
  const uint32_t raw_count = bits(NV_TABLE_PARTICLES_COUNT);
  cfg.count = static_cast<uint16_t>(
      std::clamp<uint32_t>(raw_count == 0u ? NV_PARTICLES_DEFAULT_COUNT : raw_count, 1u,
                           static_cast<uint32_t>(NV_PARTICLES_MAX_POOL_CAPACITY)));
  cfg.birth_rate = clamp_finite(f32(NV_TABLE_PARTICLES_BIRTH_RATE,
                                    static_cast<float>(NV_PARTICLES_DEFAULT_BIRTH_RATE)),
                                0.0f, 512.0f, static_cast<float>(NV_PARTICLES_DEFAULT_BIRTH_RATE));
  const uint32_t life_ms = std::clamp<uint32_t>(
      bits(NV_TABLE_PARTICLES_LIFETIME_MS, NV_PARTICLES_DEFAULT_LIFETIME_MS), 100u, 15000u);
  cfg.lifetime_s = static_cast<float>(life_ms) * 0.001f;
  cfg.velocity = clamp_finite(f32(NV_TABLE_PARTICLES_VELOCITY,
                                  static_cast<float>(NV_PARTICLES_DEFAULT_VELOCITY_PX)),
                              0.0f, 2400.0f, static_cast<float>(NV_PARTICLES_DEFAULT_VELOCITY_PX));
  const float spread_deg = clamp_finite(f32(NV_TABLE_PARTICLES_SPREAD_DEG,
                                            static_cast<float>(NV_PARTICLES_DEFAULT_SPREAD_DEG)),
                                        0.0f, 360.0f, static_cast<float>(NV_PARTICLES_DEFAULT_SPREAD_DEG));
  const float dir_raw = f32(NV_TABLE_PARTICLES_DIRECTION_DEG, -90.0f);
  const float dir_deg = std::isfinite(dir_raw) ? dir_raw : -90.0f;
  cfg.spread_rad = spread_deg * (kPi / 180.0f);
  cfg.direction_rad = dir_deg * (kPi / 180.0f);
  cfg.gravity = clamp_finite(f32(NV_TABLE_PARTICLES_GRAVITY,
                                 static_cast<float>(NV_PARTICLES_DEFAULT_GRAVITY_PX)),
                             -2000.0f, 4000.0f, static_cast<float>(NV_PARTICLES_DEFAULT_GRAVITY_PX));
  cfg.drag = clamp_finite(f32(NV_TABLE_PARTICLES_DRAG,
                              static_cast<float>(NV_PARTICLES_DEFAULT_DRAG_PCT) / 100.0f),
                          0.0f, 12.0f, static_cast<float>(NV_PARTICLES_DEFAULT_DRAG_PCT) / 100.0f);
  const float spin_deg = clamp_finite(f32(NV_TABLE_PARTICLES_SPIN_SPEED,
                                          static_cast<float>(NV_PARTICLES_DEFAULT_SPIN_DEG)),
                                      0.0f, 2160.0f, static_cast<float>(NV_PARTICLES_DEFAULT_SPIN_DEG));
  cfg.spin_speed_rad = spin_deg * (kPi / 180.0f);
  cfg.scale = clamp_finite(f32(NV_TABLE_PARTICLES_SCALE,
                               static_cast<float>(NV_PARTICLES_DEFAULT_SCALE_PCT) / 100.0f),
                           0.2f, 6.0f, static_cast<float>(NV_PARTICLES_DEFAULT_SCALE_PCT) / 100.0f);
  cfg.origin_x = clamp_finite(f32(NV_TABLE_PARTICLES_ORIGIN_X, 0.5f), 0.0f, 1.0f, 0.5f);
  cfg.origin_y = clamp_finite(f32(NV_TABLE_PARTICLES_ORIGIN_Y, 0.5f), 0.0f, 1.0f, 0.5f);
  const uint32_t plen = std::clamp<uint32_t>(
      bits(NV_TABLE_PARTICLES_PALETTE_LEN, NV_PARTICLES_MAX_PALETTE_COLORS), 1u,
      static_cast<uint32_t>(NV_PARTICLES_MAX_PALETTE_COLORS));
  cfg.palette_len = static_cast<uint8_t>(plen);
  cfg.palette[0] = table.color(row, NV_TABLE_PARTICLES_COLOR0).value_or(cfg.palette[0]);
  cfg.palette[1] = table.color(row, NV_TABLE_PARTICLES_COLOR1).value_or(cfg.palette[1]);
  cfg.palette[2] = table.color(row, NV_TABLE_PARTICLES_COLOR2).value_or(cfg.palette[2]);
  cfg.palette[3] = table.color(row, NV_TABLE_PARTICLES_COLOR3).value_or(cfg.palette[3]);
  cfg.palette[4] = table.color(row, NV_TABLE_PARTICLES_COLOR4).value_or(cfg.palette[4]);
  cfg.palette[5] = table.color(row, NV_TABLE_PARTICLES_COLOR5).value_or(cfg.palette[5]);
  return cfg;
}

struct Particle {
  float x = 0.0f;
  float y = 0.0f;
  float vx = 0.0f;
  float vy = 0.0f;
  float age = 0.0f;
  float max_age = 1.0f;
  float rotation = 0.0f;
  float angular_vel = 0.0f;
  float tumble_phase = 0.0f;
  float tumble_vel = 0.0f;
  float size = static_cast<float>(NV_PARTICLES_BASE_SIZE_PX);
  ParticleShape shape = ParticleShape::Confetti;
  host::Rgba color = pack_rgba(255, 255, 255, 255);
  bool reduced_motion = false;

  [[nodiscard]] float progress() const noexcept {
    return max_age <= 0.0f ? 1.0f : std::clamp(age / max_age, 0.0f, 1.0f);
  }

  [[nodiscard]] float alpha() const noexcept {
    const float t = progress();
    if (reduced_motion) {
      return std::clamp(std::sin(t * kPi), 0.0f, 1.0f) * 0.92f;
    }
    const float fade_in = std::min(1.0f, t / 0.08f);
    float fade_out = 1.0f;
    if (t > 0.65f) {
      const float inv = 1.0f - std::clamp((t - 0.65f) / 0.35f, 0.0f, 1.0f);
      fade_out = inv * inv;
    }
    return std::clamp(fade_in * fade_out, 0.0f, 1.0f);
  }

  [[nodiscard]] float life_scale() const noexcept {
    const float t = progress();
    if (reduced_motion) {
      return 0.55f + 0.50f * std::max(0.0f, std::sin(t * kPi));
    }
    const float pop = std::min(1.0f, t / 0.10f);
    return std::max(0.1f, (0.5f + 0.5f * pop) * (1.0f - 0.25f * t * t));
  }

  [[nodiscard]] float tumble_scale_x() const noexcept {
    if (reduced_motion || shape != ParticleShape::Confetti) return 1.0f;
    return std::max(0.15f, std::fabs(std::cos(tumble_phase)));
  }
};

class ParticlePool final {
 public:
  explicit ParticlePool(uint64_t salt = 0u) noexcept : salt_(salt), rng_(salt ^ 0x9E3779B97F4A7C15ULL) {}

  [[nodiscard]] size_t active_count() const noexcept { return active_; }
  [[nodiscard]] const Particle* data() const noexcept { return particles_.data(); }
  [[nodiscard]] bool is_active() const noexcept { return !paused_ && (active_ > 0u || streaming_); }

  void reset() noexcept {
    active_ = 0u;
    last_burst_seq_ = 0u;
    stream_acc_ = 0.0f;
    streaming_ = false;
    paused_ = false;
  }

  bool sync_config(const ParticleConfig& cfg, float w, float h) noexcept {
    paused_ = cfg.paused();
    streaming_ = (cfg.mode == EmissionMode::Stream && cfg.birth_rate > 0.0f);
    bool bursted = false;
    if (cfg.burst_seq != last_burst_seq_) {
      if (cfg.burst_seq > last_burst_seq_ && cfg.burst_seq > 0u) {
        spawn_burst(cfg, w, h);
        bursted = true;
      }
      last_burst_seq_ = cfg.burst_seq;
    }
    return bursted;
  }

  void spawn_burst(const ParticleConfig& cfg, float w, float h) noexcept {
    if (!std::isfinite(w) || !std::isfinite(h) || w <= 0.0f || h <= 0.0f) return;
    rng_ = ((static_cast<uint64_t>(cfg.burst_seq) << 32) ^ salt_ ^ 0xD1B54A32D192ED03ULL) ^
           0x9E3779B97F4A7C15ULL;
    size_t target = cfg.count;
    if (cfg.reduced_motion()) {
      target = std::min<size_t>(target, NV_PARTICLES_REDUCED_MOTION_MAX_COUNT);
    }
    target = std::min<size_t>(target, NV_PARTICLES_MAX_POOL_CAPACITY);
    for (size_t i = 0; i < target; ++i) {
      spawn_one(cfg, w, h, i);
    }
  }

  bool step(const ParticleConfig& cfg, float dt_s, float w, float h) noexcept {
    paused_ = cfg.paused();
    streaming_ = (cfg.mode == EmissionMode::Stream && cfg.birth_rate > 0.0f);
    if (paused_) return false;
    const float max_dt = static_cast<float>(NV_PARTICLES_MAX_DT_MS) * 0.001f;
    const float dt = (std::isfinite(dt_s) && dt_s > 0.0f) ? std::min(dt_s, max_dt) : 0.0f;
    if (dt > 0.0f) {
      if (streaming_ && w > 0.0f && h > 0.0f) {
        const float rate = cfg.reduced_motion() ? std::min(cfg.birth_rate, 8.0f) : cfg.birth_rate;
        stream_acc_ += rate * dt;
        const size_t n = std::min<size_t>(static_cast<size_t>(std::floor(stream_acc_)), 32u);
        if (n > 0u) {
          stream_acc_ -= static_cast<float>(n);
          for (size_t i = 0; i < n; ++i) spawn_one(cfg, w, h, i);
        }
      } else {
        stream_acc_ = 0.0f;
      }

      const float damp = cfg.drag > 0.0f ? std::exp(-cfg.drag * dt) : 1.0f;
      const float grav_dt = cfg.gravity * dt;
      size_t i = 0u;
      while (i < active_) {
        Particle& p = particles_[i];
        p.age += dt;
        if (p.age >= p.max_age) {
          --active_;
          if (i < active_) particles_[i] = particles_[active_];
          continue;
        }
        if (!p.reduced_motion) {
          p.vx *= damp;
          p.vy = p.vy * damp + grav_dt;
          p.x += p.vx * dt;
          p.y += p.vy * dt;
          p.rotation += p.angular_vel * dt;
          p.tumble_phase += p.tumble_vel * dt;
        } else {
          p.rotation += p.angular_vel * dt * 0.15f;
        }
        ++i;
      }
    }
    return is_active();
  }

 private:
  [[nodiscard]] uint64_t next_u64() noexcept {
    rng_ += 0x9E3779B97F4A7C15ULL;
    uint64_t z = rng_;
    z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ULL;
    z = (z ^ (z >> 27)) * 0x94D049BB133111EBULL;
    return z ^ (z >> 31);
  }

  [[nodiscard]] float next_f32() noexcept {
    return static_cast<float>(static_cast<uint32_t>(next_u64() >> 40)) * (1.0f / 16777216.0f);
  }

  [[nodiscard]] float next_signed() noexcept { return next_f32() * 2.0f - 1.0f; }

  void spawn_one(const ParticleConfig& cfg, float w, float h, size_t index) noexcept {
    size_t slot = 0u;
    if (active_ < NV_PARTICLES_MAX_POOL_CAPACITY) {
      slot = active_++;
    } else {
      float max_prog = -1.0f;
      for (size_t k = 0; k < active_; ++k) {
        const float pr = particles_[k].progress();
        if (pr > max_prog) {
          max_prog = pr;
          slot = k;
        }
      }
    }

    const bool reduced = cfg.reduced_motion();
    float x = cfg.origin_x * w;
    float y = cfg.origin_y * h;
    if (reduced) {
      x = (0.12f + next_f32() * 0.76f) * w;
      y = (0.14f + next_f32() * 0.72f) * h;
    } else {
      switch (cfg.emitter_shape) {
        case EmitterShape::Point: break;
        case EmitterShape::Line: x += next_signed() * (w * 0.40f); break;
        case EmitterShape::Rect:
          x = next_f32() * w;
          y = next_f32() * h;
          break;
        case EmitterShape::Circle: {
          const float rad = std::min(w, h) * 0.35f * std::sqrt(next_f32());
          const float th = next_f32() * kTau;
          x += std::cos(th) * rad;
          y += std::sin(th) * rad;
          break;
        }
      }
    }

    float vx = 0.0f;
    float vy = 0.0f;
    if (!reduced) {
      const float angle = cfg.direction_rad + next_signed() * (cfg.spread_rad * 0.5f);
      const float speed = cfg.velocity * (0.55f + next_f32() * 0.75f);
      vx = std::cos(angle) * speed;
      vy = std::sin(angle) * speed;
    }

    const float max_age = std::max(0.12f, cfg.lifetime_s * (0.72f + next_f32() * 0.56f));
    const float size = static_cast<float>(NV_PARTICLES_BASE_SIZE_PX) * cfg.scale * (0.70f + next_f32() * 0.65f);
    const size_t plen = std::clamp<size_t>(cfg.palette_len, 1u, NV_PARTICLES_MAX_PALETTE_COLORS);
    const host::Rgba color = cfg.palette[(index + static_cast<size_t>(next_u64())) % plen];

    Particle p{};
    p.x = x;
    p.y = y;
    p.vx = vx;
    p.vy = vy;
    p.age = 0.0f;
    p.max_age = max_age;
    p.rotation = next_f32() * kTau;
    p.angular_vel = next_signed() * cfg.spin_speed_rad * 1.4f;
    p.tumble_phase = next_f32() * kTau;
    p.tumble_vel = (0.6f + next_f32() * 1.2f) * std::max(cfg.spin_speed_rad, 3.5f);
    p.size = size;
    p.shape = reduced ? ParticleShape::Sparkle : cfg.shape;
    p.color = color;
    p.reduced_motion = reduced;
    particles_[slot] = p;
  }

  std::array<Particle, NV_PARTICLES_MAX_POOL_CAPACITY> particles_{};
  size_t active_ = 0u;
  uint64_t salt_ = 0u;
  uint64_t rng_ = 0u;
  uint32_t last_burst_seq_ = 0u;
  float stream_acc_ = 0.0f;
  bool streaming_ = false;
  bool paused_ = false;
};

}  // namespace nv::particles_cxx
