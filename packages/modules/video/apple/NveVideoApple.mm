#import "NveVideoApple.h"
#include "nve_video_apple_core.h"

static_assert(static_cast<int32_t>(NVE_VIDEO_APPLE_OK) == static_cast<int32_t>(NVE_MOD_OK),
              "NVE_VIDEO_APPLE_OK mismatch");
static_assert(static_cast<int32_t>(NVE_VIDEO_APPLE_ERR_UNSUPPORTED) ==
                  static_cast<int32_t>(NVE_MOD_UNSUPPORTED),
              "UNSUPPORTED mismatch");
static_assert(static_cast<int32_t>(NVE_VIDEO_APPLE_ERR_INVALID_ARG) ==
                  static_cast<int32_t>(NVE_MOD_INVALID_ARG),
              "INVALID_ARG mismatch");
static_assert(static_cast<int32_t>(NVE_VIDEO_APPLE_ERR_NOT_FOUND) ==
                  static_cast<int32_t>(NVE_MOD_NOT_FOUND),
              "NOT_FOUND mismatch");
static_assert(static_cast<int32_t>(NVE_VIDEO_APPLE_ERR_INTERNAL) ==
                  static_cast<int32_t>(NVE_MOD_INTERNAL_ERROR),
              "INTERNAL_ERROR mismatch");

namespace nve::video::apple {

namespace {

inline void throw_if_err(int32_t st, const char* msg) {
  if (st != NVE_VIDEO_APPLE_OK) {
    throw nve::host::DirectError(st, msg);
  }
}

inline NveSurfaceToken make_token(uint32_t surfaceId, uint32_t reloadGen) noexcept {
  NveSurfaceToken t{};
  t.surface_id = surfaceId;
  t.reload_gen = surfaceId == 0u ? 0u : reloadGen;
  return t;
}

}  // namespace

AppleVideoHost::AppleVideoHost(NveVideoAppleRegistryRef registry) noexcept
    : registry_(registry != nullptr ? registry : nve_video_apple_shared_registry()),
      owns_registry_(false) {
  nve_video_apple_registry_retain(registry_);
}

AppleVideoHost::AppleVideoHost(bool isolated) noexcept
    : registry_(isolated ? nve_video_apple_registry_create() : nve_video_apple_shared_registry()),
      owns_registry_(isolated) {}

AppleVideoHost::~AppleVideoHost() {
  setEventSink(NveDirectEventSink{nullptr, nullptr});
  if (registry_ != nullptr) {
    if (owns_registry_) {
      nve_video_apple_registry_destroy(registry_);
    } else {
      nve_video_apple_registry_release(registry_);
    }
    registry_ = nullptr;
  }
}

NveDirectEventSink AppleVideoHost::loadSink() const noexcept {
  std::lock_guard<std::mutex> lock(sink_mu_);
  return sink_;
}

void AppleVideoHost::setEventSink(NveDirectEventSink sink) noexcept {
  {
    std::lock_guard<std::mutex> lock(sink_mu_);
    sink_ = sink;
  }
  if (sink.emit_fn != nullptr) {
    NveVideoAppleEventCallbacks cb{};
    cb.ctx = this;
    cb.on_ready = &AppleVideoHost::cbReady;
    cb.on_state_changed = &AppleVideoHost::cbStateChanged;
    cb.on_progress = &AppleVideoHost::cbProgress;
    cb.on_ended = &AppleVideoHost::cbEnded;
    cb.on_error = &AppleVideoHost::cbError;
    nve_video_apple_set_callbacks(registry_, &cb);
  } else {
    nve_video_apple_clear_callbacks(registry_, this);
  }
}

void AppleVideoHost::cbReady(void* ctx, uint32_t surfaceId, uint32_t reloadGen, uint32_t sessionId,
                             uint64_t durationMs, uint32_t width, uint32_t height) noexcept {
  auto* self = static_cast<AppleVideoHost*>(ctx);
  if (self == nullptr) return;
  const NveDirectEventSink s = self->loadSink();
  if (s.emit_fn == nullptr) return;
  (void)nve::hybrid::VideoHostRegistration::pushReady(
      s, make_token(surfaceId, reloadGen), sessionId, durationMs, width, height);
}

void AppleVideoHost::cbStateChanged(void* ctx, uint32_t surfaceId, uint32_t reloadGen,
                                    uint32_t sessionId, uint8_t state) noexcept {
  auto* self = static_cast<AppleVideoHost*>(ctx);
  if (self == nullptr || state > static_cast<uint8_t>(nve::hybrid::VideoPlaybackState::Failed)) {
    return;
  }
  const NveDirectEventSink s = self->loadSink();
  if (s.emit_fn == nullptr) return;
  (void)nve::hybrid::VideoHostRegistration::pushStateChanged(
      s, make_token(surfaceId, reloadGen), sessionId,
      static_cast<nve::hybrid::VideoPlaybackState>(state));
}

void AppleVideoHost::cbProgress(void* ctx, uint32_t surfaceId, uint32_t reloadGen,
                                uint32_t sessionId, uint64_t positionMs, uint64_t durationMs,
                                uint64_t bufferedMs) noexcept {
  auto* self = static_cast<AppleVideoHost*>(ctx);
  if (self == nullptr) return;
  const NveDirectEventSink s = self->loadSink();
  if (s.emit_fn == nullptr) return;
  (void)nve::hybrid::VideoHostRegistration::pushProgress(
      s, make_token(surfaceId, reloadGen), sessionId, positionMs, durationMs, bufferedMs);
}

void AppleVideoHost::cbEnded(void* ctx, uint32_t surfaceId, uint32_t reloadGen,
                             uint32_t sessionId) noexcept {
  auto* self = static_cast<AppleVideoHost*>(ctx);
  if (self == nullptr) return;
  const NveDirectEventSink s = self->loadSink();
  if (s.emit_fn == nullptr) return;
  (void)nve::hybrid::VideoHostRegistration::pushEnded(
      s, make_token(surfaceId, reloadGen), sessionId);
}

void AppleVideoHost::cbError(void* ctx, uint32_t surfaceId, uint32_t reloadGen, uint32_t sessionId,
                             int32_t code, const char* msgUtf8, size_t msgLen) noexcept {
  auto* self = static_cast<AppleVideoHost*>(ctx);
  if (self == nullptr) return;
  const NveDirectEventSink s = self->loadSink();
  if (s.emit_fn == nullptr) return;
  const std::string_view msg = (msgUtf8 != nullptr && msgLen > 0u)
                                   ? std::string_view(msgUtf8, msgLen)
                                   : std::string_view("Video playback failed");
  (void)nve::hybrid::VideoHostRegistration::pushError(
      s, make_token(surfaceId, reloadGen), sessionId, code, msg);
}

nve::hybrid::VideoCapabilities AppleVideoHost::capabilities(NveSurfaceToken /*surface*/) {
  nve::hybrid::VideoCapabilities caps{};
  nve_video_apple_capabilities(&caps.supported, &caps.supportsHardwareDecode,
                               &caps.supportsExternalTexture, &caps.supportsRateControl,
                               &caps.supportsPip);
  return caps;
}

uint32_t AppleVideoHost::createSession(NveSurfaceToken surface,
                                       const nve::hybrid::VideoPlayerConfig& config) {
  NveVideoAppleConfig raw{};
  raw.source_uri = config.sourceUri.empty() ? nullptr : config.sourceUri.data();
  raw.source_uri_len = config.sourceUri.size();
  raw.autoplay = config.autoplay;
  raw.muted = config.muted;
  raw.looping = config.looping;
  raw.allow_background_audio = config.allowBackgroundAudio;
  raw.volume = config.volume;
  raw.playback_rate = config.playbackRate;
  raw.progress_interval_ms = config.progressIntervalMs;
  uint32_t sid = 0u;
  throw_if_err(nve_video_apple_create_session(
                   registry_, surface.surface_id, surface.reload_gen, &raw, &sid),
               "Apple video createSession failed");
  return sid;
}

void AppleVideoHost::closeSession(NveSurfaceToken surface, uint32_t sessionId) {
  throw_if_err(
      nve_video_apple_close_session(registry_, surface.surface_id, surface.reload_gen, sessionId),
      "Apple video closeSession failed");
}

void AppleVideoHost::setSource(NveSurfaceToken surface, uint32_t sessionId,
                               std::string_view uri) {
  throw_if_err(nve_video_apple_set_source(
                   registry_, surface.surface_id, surface.reload_gen, sessionId, uri.data(), uri.size()),
               "Apple video setSource failed");
}

void AppleVideoHost::play(NveSurfaceToken surface, uint32_t sessionId) {
  throw_if_err(nve_video_apple_play(registry_, surface.surface_id, surface.reload_gen, sessionId),
               "Apple video play failed");
}

void AppleVideoHost::pause(NveSurfaceToken surface, uint32_t sessionId) {
  throw_if_err(nve_video_apple_pause(registry_, surface.surface_id, surface.reload_gen, sessionId),
               "Apple video pause failed");
}

void AppleVideoHost::seekMs(NveSurfaceToken surface, uint32_t sessionId, uint64_t positionMs) {
  throw_if_err(
      nve_video_apple_seek_ms(registry_, surface.surface_id, surface.reload_gen, sessionId, positionMs),
      "Apple video seekMs failed");
}

void AppleVideoHost::setVolume(NveSurfaceToken surface, uint32_t sessionId, float volume) {
  throw_if_err(
      nve_video_apple_set_volume(registry_, surface.surface_id, surface.reload_gen, sessionId, volume),
      "Apple video setVolume failed");
}

void AppleVideoHost::setMuted(NveSurfaceToken surface, uint32_t sessionId, bool muted) {
  throw_if_err(
      nve_video_apple_set_muted(registry_, surface.surface_id, surface.reload_gen, sessionId, muted),
      "Apple video setMuted failed");
}

void AppleVideoHost::setLooping(NveSurfaceToken surface, uint32_t sessionId, bool looping) {
  throw_if_err(
      nve_video_apple_set_looping(registry_, surface.surface_id, surface.reload_gen, sessionId, looping),
      "Apple video setLooping failed");
}

void AppleVideoHost::setPlaybackRate(NveSurfaceToken surface, uint32_t sessionId, float rate) {
  throw_if_err(nve_video_apple_set_playback_rate(
                   registry_, surface.surface_id, surface.reload_gen, sessionId, rate),
               "Apple video setPlaybackRate failed");
}

void AppleVideoHost::setAllowBackgroundAudio(NveSurfaceToken surface, uint32_t sessionId,
                                             bool allow) {
  throw_if_err(nve_video_apple_set_allow_background_audio(
                   registry_, surface.surface_id, surface.reload_gen, sessionId, allow),
               "Apple video setAllowBackgroundAudio failed");
}

void AppleVideoHost::setProgressIntervalMs(NveSurfaceToken surface, uint32_t sessionId,
                                           uint32_t intervalMs) {
  throw_if_err(nve_video_apple_set_progress_interval_ms(
                   registry_, surface.surface_id, surface.reload_gen, sessionId, intervalMs),
               "Apple video setProgressIntervalMs failed");
}

nve::hybrid::VideoPlaybackSnapshot AppleVideoHost::playbackState(NveSurfaceToken surface,
                                                                 uint32_t sessionId) {
  NveVideoAppleSnapshot raw{};
  throw_if_err(nve_video_apple_playback_state(
                   registry_, surface.surface_id, surface.reload_gen, sessionId, &raw),
               "Apple video playbackState failed");
  nve::hybrid::VideoPlaybackSnapshot out{};
  out.positionMs = raw.position_ms;
  out.durationMs = raw.duration_ms;
  out.bufferedMs = raw.buffered_ms;
  out.volume = raw.volume;
  out.playbackRate = raw.playback_rate;
  out.videoWidth = raw.video_width;
  out.videoHeight = raw.video_height;
  out.state = static_cast<nve::hybrid::VideoPlaybackState>(raw.state);
  out.muted = raw.muted;
  out.looping = raw.looping;
  out.allowBackgroundAudio = raw.allow_background_audio;
  out.reserved = 0u;
  return out;
}

void AppleVideoHost::onSurfaceTeardown(NveSurfaceToken surface) noexcept {
  nve_video_apple_on_surface_teardown(registry_, surface.surface_id, surface.reload_gen);
}

}  // namespace nve::video::apple
