// Standalone C++20 particle player (`nv::particles_cxx::ParticlesPlayer`) requiring no
// `NvSceneReader` or `NvHost`: owns a `ParticleConfig` and zero-allocation `ParticlePool`,
// tracks 0 Hz idle state, and notifies `on_burst_complete` when one-shot bursts expire.
#pragma once

#include <nv/particles/pool.hpp>

#include <chrono>
#include <cstdint>
#include <functional>
#include <utility>

namespace nv::particles_cxx {

class ParticlesPlayer final {
 public:
  explicit ParticlesPlayer(ParticleConfig config = ParticleConfig::confetti(),
                           uint64_t salt = 0u) noexcept
      : config_(config), pool_(salt) {}

  [[nodiscard]] const ParticleConfig& config() const noexcept { return config_; }
  [[nodiscard]] const ParticlePool& pool() const noexcept { return pool_; }
  [[nodiscard]] size_t active_count() const noexcept { return pool_.active_count(); }
  [[nodiscard]] const Particle* particles() const noexcept { return pool_.data(); }

  [[nodiscard]] bool is_active() const noexcept {
    if (config_.paused()) return false;
    return pool_.is_active() ||
           (config_.mode == EmissionMode::Stream && config_.birth_rate > 0.0f);
  }

  void set_on_burst_complete(std::function<void()> callback) {
    on_burst_complete_ = std::move(callback);
  }

  void set_config(const ParticleConfig& next, float w = 0.0f, float h = 0.0f) noexcept {
    config_ = next;
    if (w > 0.0f && h > 0.0f) {
      if (pool_.sync_config(config_, w, h)) {
        has_tick_ = false;
        if (config_.mode == EmissionMode::Burst) {
          had_active_burst_ = true;
        }
      }
    }
  }

  uint32_t fire_burst(float w = 0.0f, float h = 0.0f) noexcept {
    config_.burst_seq += 1u;
    if (w > 0.0f && h > 0.0f) {
      if (pool_.sync_config(config_, w, h)) {
        has_tick_ = false;
        if (config_.mode == EmissionMode::Burst) {
          had_active_burst_ = true;
        }
      }
    }
    return config_.burst_seq;
  }

  void reset() noexcept {
    pool_.reset();
    has_tick_ = false;
    had_active_burst_ = false;
  }

  /// Steps the simulation by `dt_s` seconds inside `(w, h)` logical pixels.
  /// Returns `true` while another frame is needed and `false` when idle (0 Hz).
  bool step(float dt_s, float w, float h) {
    if (w <= 0.0f || h <= 0.0f) return false;
    if (pool_.sync_config(config_, w, h) && config_.mode == EmissionMode::Burst) {
      had_active_burst_ = true;
    }
    const bool active = pool_.step(config_, dt_s, w, h);
    if (!active) {
      has_tick_ = false;
      if (had_active_burst_ && !config_.paused() && config_.mode == EmissionMode::Burst &&
          pool_.active_count() == 0u) {
        had_active_burst_ = false;
        if (on_burst_complete_) {
          on_burst_complete_();
        }
      }
    }
    return active;
  }

  /// Steps the simulation using `std::chrono::steady_clock::now()`.
  /// Returns `true` while another frame is needed and `false` when idle (0 Hz).
  bool step_now(float w, float h) {
    if (w <= 0.0f || h <= 0.0f) return false;
    const bool bursted = pool_.sync_config(config_, w, h);
    if (bursted && config_.mode == EmissionMode::Burst) {
      had_active_burst_ = true;
    }
    const auto now = std::chrono::steady_clock::now();
    float dt_s = 0.016f;
    if (has_tick_ && !bursted) {
      dt_s = std::chrono::duration<float>(now - last_tick_).count();
    }
    last_tick_ = now;
    has_tick_ = true;
    return step(dt_s, w, h);
  }

 private:
  ParticleConfig config_{};
  ParticlePool pool_{};
  std::chrono::steady_clock::time_point last_tick_{};
  bool has_tick_ = false;
  bool had_active_burst_ = false;
  std::function<void()> on_burst_complete_{};
};

}  // namespace nv::particles_cxx
