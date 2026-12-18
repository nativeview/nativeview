// Shared C++20 Video session-table, surface-ownership, POD builders, progress-timer throttling,
// and `nv.video_player` table row reader reused across GTK4, Qt 6, and Windows leaves.
#pragma once

#include <nv/video/VideoHybridSpec.generated.hpp>
#include <nv/video/nv_video_tables.generated.h>
#include <nv/video/validation.hpp>

#include <nv/host/scene_reader.hpp>
#include <nv/host/surface_sessions.hpp>
#include <nv/host/table_reader.hpp>

#include <cstddef>
#include <cstdint>
#include <memory>
#include <mutex>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nv::video_cxx {

/// Returns an honest all-false `VideoCapabilities` POD when no native media backend is available.
[[nodiscard]] constexpr nv::hybrid::VideoCapabilities make_unsupported_capabilities() noexcept {
  nv::hybrid::VideoCapabilities out{};
  out.supported = false;
  out.supportsHardwareDecode = false;
  out.supportsExternalTexture = false;
  out.supportsRateControl = false;
  out.supportsPip = false;
  return out;
}

/// Returns a `VideoCapabilities` POD for a live desktop media backend.
[[nodiscard]] constexpr nv::hybrid::VideoCapabilities make_supported_capabilities(
    bool hardware_decode = true, bool external_texture = false, bool rate_control = true,
    bool pip = false) noexcept {
  nv::hybrid::VideoCapabilities out{};
  out.supported = true;
  out.supportsHardwareDecode = hardware_decode;
  out.supportsExternalTexture = external_texture;
  out.supportsRateControl = rate_control;
  out.supportsPip = pip;
  return out;
}

/// Validated normalized `VideoPlayerConfig` fields.
struct ValidatedConfig {
  std::string source_uri;
  float volume = 1.0f;
  float playback_rate = 1.0f;
};

/// Validates `VideoPlayerConfig` (URI allowlist, finite volume, finite positive playback rate) or
/// throws `DirectError(NV_MOD_INVALID_ARG)`.
[[nodiscard]] inline ValidatedConfig validate_config_or_throw(
    const nv::hybrid::VideoPlayerConfig& cfg) {
  const auto uri = validate_media_uri(cfg.sourceUri);
  if (!uri.has_value()) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "disallowed video source_uri");
  }
  const auto vol = validate_volume(cfg.volume);
  if (!vol.has_value()) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "non-finite video volume");
  }
  const auto rate = validate_playback_rate(cfg.playbackRate);
  if (!rate.has_value()) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid video playback_rate");
  }
  return ValidatedConfig{std::string(*uri), *vol, *rate};
}

[[nodiscard]] inline std::string validate_uri_or_throw(std::string_view uri) {
  const auto v = validate_media_uri(uri);
  if (!v.has_value()) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "disallowed video source_uri");
  }
  return std::string(*v);
}

[[nodiscard]] inline float validate_volume_or_throw(float volume) {
  const auto v = validate_volume(volume);
  if (!v.has_value()) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "non-finite video volume");
  }
  return *v;
}

[[nodiscard]] inline float validate_rate_or_throw(float rate) {
  const auto r = validate_playback_rate(rate);
  if (!r.has_value()) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid video playback_rate");
  }
  return *r;
}

/// Builds an initial `VideoPlaybackSnapshot` from a validated config.
[[nodiscard]] inline nv::hybrid::VideoPlaybackSnapshot make_initial_snapshot(
    const nv::hybrid::VideoPlayerConfig& cfg, float clamped_vol, float clamped_rate) noexcept {
  nv::hybrid::VideoPlaybackSnapshot snap{};
  snap.positionMs = 0u;
  snap.durationMs = 0u;
  snap.bufferedMs = 0u;
  snap.volume = clamped_vol;
  snap.playbackRate = clamped_rate;
  snap.videoWidth = 0u;
  snap.videoHeight = 0u;
  snap.state = nv::hybrid::VideoPlaybackState::Loading;
  snap.muted = cfg.muted;
  snap.looping = cfg.looping;
  snap.allowBackgroundAudio = cfg.allowBackgroundAudio;
  snap.reserved = 0u;
  return snap;
}

/// Throttles periodic `progress` event emission; `interval_ms == 0` disables emission completely.
struct ProgressThrottle {
  uint32_t interval_ms = 0u;
  bool has_last = false;
  uint64_t last_emit_ms = 0u;

  void set_interval(uint32_t ms) noexcept {
    interval_ms = ms;
    has_last = false;
    last_emit_ms = 0u;
  }

  [[nodiscard]] bool enabled() const noexcept { return interval_ms > 0u; }

  /// Returns `true` when enough monotonic milliseconds have elapsed to emit a `progress` event.
  [[nodiscard]] bool should_emit(uint64_t now_ms) noexcept {
    if (interval_ms == 0u) return false;
    if (!has_last || now_ms < last_emit_ms || (now_ms - last_emit_ms) >= interval_ms) {
      has_last = true;
      last_emit_ms = now_ms;
      return true;
    }
    return false;
  }
};

/// Decoded presentation row from `nv.video_player`.
struct VideoPlayerRowState {
  uint32_t session_id = 0u;
  uint32_t fit = NV_VIDEO_RESIZE_MODE_CONTAIN;
  bool controls = true;
  uint32_t sampling = NV_IMAGE_SAMPLING_AUTO;
  std::string poster_uri;
  std::string initial_src;

  bool operator==(const VideoPlayerRowState&) const = default;
};

/// Reads `nv.video_player` fields for scene node `index`.
[[nodiscard]] inline bool read_player_row(const nv::host::SceneReader& scene,
                                          const nv::host::TableReader& table,
                                          uint32_t index,
                                          VideoPlayerRowState& out) {
  const auto r = table.row_of_node(index);
  if (!r) return false;
  out.session_id = table.u32(*r, NV_TABLE_VIDEO_PLAYER_SESSION_ID).value_or(0u);
  const uint32_t raw_fit =
      table.enum_value(*r, NV_TABLE_VIDEO_PLAYER_FIT).value_or(NV_VIDEO_RESIZE_MODE_CONTAIN);
  out.fit = (raw_fit <= NV_VIDEO_RESIZE_MODE_FILL) ? raw_fit : NV_VIDEO_RESIZE_MODE_CONTAIN;
  out.controls = table.boolean(*r, NV_TABLE_VIDEO_PLAYER_CONTROLS).value_or(true);
  const uint32_t raw_sampling =
      table.enum_value(*r, NV_TABLE_VIDEO_PLAYER_SAMPLING).value_or(NV_IMAGE_SAMPLING_AUTO);
  out.sampling = (raw_sampling <= NV_IMAGE_SAMPLING_HIGH) ? raw_sampling : NV_IMAGE_SAMPLING_AUTO;
  if (const auto sp = table.str(*r, NV_TABLE_VIDEO_PLAYER_POSTER_URI)) {
    const std::string_view poster = scene.text(sp->offset, sp->len).value_or(std::string_view{});
    out.poster_uri.assign(poster.data(), poster.size());
  } else {
    out.poster_uri.clear();
  }
  if (const auto sp = table.str(*r, NV_TABLE_VIDEO_PLAYER_INITIAL_SRC)) {
    const std::string_view init = scene.text(sp->offset, sp->len).value_or(std::string_view{});
    out.initial_src.assign(init.data(), init.size());
  } else {
    out.initial_src.clear();
  }
  return true;
}

/// Pushes `StateChanged` for a surface-owned session (unscoped sessions and a detached sink
/// have no listener).
inline void push_state(NvDirectEventSink sink, NvSurfaceToken owner, uint32_t session_id,
                       nv::hybrid::VideoPlaybackState next) noexcept {
  if (sink.emit_fn == nullptr || owner.surface_id == 0u) return;
  (void)nv::hybrid::VideoHostRegistration::pushStateChanged(sink, owner, session_id, next);
}

/// Moves `s.snapshot.state` to `next` and pushes the change (a no-op when already there).
template <class SessionT>
void transition_state(NvDirectEventSink sink, SessionT& s, nv::hybrid::VideoPlaybackState next) noexcept {
  if (s.snapshot.state == next) return;
  s.snapshot.state = next;
  push_state(sink, s.owner, s.session_id, next);
}

/// `NV_MOD_NOT_FOUND` message of every Video session lookup.
inline constexpr char kSessionNotFound[] = "Video session not found";

/// Surface-scoped Video session registry.
template <class SessionT>
using SessionTable = nv::host::SessionTable<SessionT, kSessionNotFound>;

}  // namespace nv::video_cxx
