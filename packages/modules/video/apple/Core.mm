#import <nv/video/apple/host.h>
#include <nv/host/service_registry.hpp>
#include "nv/video/apple/core.h"

static_assert(static_cast<int32_t>(NV_VIDEO_APPLE_OK) == static_cast<int32_t>(NV_MOD_OK),
              "NV_VIDEO_APPLE_OK mismatch");
static_assert(static_cast<int32_t>(NV_VIDEO_APPLE_ERR_UNSUPPORTED) ==
                  static_cast<int32_t>(NV_MOD_UNSUPPORTED),
              "UNSUPPORTED mismatch");
static_assert(static_cast<int32_t>(NV_VIDEO_APPLE_ERR_INVALID_ARG) ==
                  static_cast<int32_t>(NV_MOD_INVALID_ARG),
              "INVALID_ARG mismatch");
static_assert(static_cast<int32_t>(NV_VIDEO_APPLE_ERR_NOT_FOUND) ==
                  static_cast<int32_t>(NV_MOD_NOT_FOUND),
              "NOT_FOUND mismatch");
static_assert(static_cast<int32_t>(NV_VIDEO_APPLE_ERR_INTERNAL) ==
                  static_cast<int32_t>(NV_MOD_INTERNAL_ERROR),
              "INTERNAL_ERROR mismatch");

namespace nv::video::apple {

namespace {

inline void throw_if_err(int32_t st, const char* msg) {
  if (st != NV_VIDEO_APPLE_OK) {
    throw nv::host::DirectError(st, msg);
  }
}

inline NvSurfaceToken make_token(uint32_t surfaceId, uint32_t reloadGen) noexcept {
  NvSurfaceToken t{};
  t.surface_id = surfaceId;
  t.reload_gen = surfaceId == 0u ? 0u : reloadGen;
  return t;
}

}  // namespace

AppleVideoHost::AppleVideoHost(NvVideoAppleRegistryRef registry) noexcept
    : registry_(registry), owns_registry_(false) {
  if (registry != nullptr) nv_video_apple_registry_retain(registry);
}

AppleVideoHost::AppleVideoHost(bool isolated) noexcept
    : registry_(isolated ? nv_video_apple_registry_create() : nullptr),
      owns_registry_(isolated) {}

NvVideoAppleRegistryRef AppleVideoHost::ensureRegistry() const noexcept {
  if (auto* reg = registry_.load(std::memory_order_acquire); reg != nullptr) return reg;
  std::lock_guard<std::mutex> lock(init_mu_);
  if (auto* reg = registry_.load(std::memory_order_relaxed); reg != nullptr) return reg;
  if (destroyed_) return nullptr;
  auto* created = nv_video_apple_shared_registry();
  nv_video_apple_registry_retain(created);
  const auto sink = loadSink();
  if (sink.emit_fn != nullptr) {
    const_cast<AppleVideoHost*>(this)->bindCallbacks(created, sink);
  }
  registry_.store(created, std::memory_order_release);
  return created;
}

NvVideoAppleRegistryRef AppleVideoHost::requireRegistry() const {
  auto* reg = ensureRegistry();
  if (reg == nullptr) {
    throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "Apple video host destroyed");
  }
  return reg;
}

NvVideoAppleRegistryRef AppleVideoHost::registry() const noexcept { return ensureRegistry(); }

void AppleVideoHost::bindCallbacks(NvVideoAppleRegistryRef reg, NvDirectEventSink sink) noexcept {
  if (reg == nullptr) return;
  if (sink.emit_fn != nullptr) {
    NvVideoAppleEventCallbacks cb{};
    cb.ctx = this;
    cb.on_ready = &AppleVideoHost::cbReady;
    cb.on_state_changed = &AppleVideoHost::cbStateChanged;
    cb.on_progress = &AppleVideoHost::cbProgress;
    cb.on_ended = &AppleVideoHost::cbEnded;
    cb.on_error = &AppleVideoHost::cbError;
    nv_video_apple_set_callbacks(reg, &cb);
  } else {
    nv_video_apple_clear_callbacks(reg, this);
  }
}

AppleVideoHost::~AppleVideoHost() {
  NvVideoAppleRegistryRef reg = nullptr;
  {
    std::lock_guard<std::mutex> init_lock(init_mu_);
    destroyed_ = true;
    {
      std::lock_guard<std::mutex> sink_lock(sink_mu_);
      sink_ = NvDirectEventSink{nullptr, nullptr};
    }
    reg = registry_.exchange(nullptr, std::memory_order_acq_rel);
    if (reg != nullptr) {
      nv_video_apple_clear_callbacks(reg, this);
    }
  }
  if (reg != nullptr) {
    if (owns_registry_) {
      nv_video_apple_registry_destroy(reg);
    } else {
      nv_video_apple_registry_release(reg);
    }
  }
}

NvDirectEventSink AppleVideoHost::loadSink() const noexcept {
  std::lock_guard<std::mutex> lock(sink_mu_);
  return sink_;
}

void AppleVideoHost::setEventSink(NvDirectEventSink sink) noexcept {
  std::lock_guard<std::mutex> init_lock(init_mu_);
  if (destroyed_) return;
  {
    std::lock_guard<std::mutex> sink_lock(sink_mu_);
    sink_ = sink;
  }
  if (auto* reg = registry_.load(std::memory_order_relaxed); reg != nullptr) {
    bindCallbacks(reg, sink);
  }
}

void AppleVideoHost::cbReady(void* ctx, uint32_t surfaceId, uint32_t reloadGen, uint32_t sessionId,
                             uint64_t durationMs, uint32_t width, uint32_t height) noexcept {
  auto* self = static_cast<AppleVideoHost*>(ctx);
  if (self == nullptr) return;
  const NvDirectEventSink s = self->loadSink();
  if (s.emit_fn == nullptr) return;
  (void)nv::hybrid::VideoHostRegistration::pushReady(
      s, make_token(surfaceId, reloadGen), sessionId, durationMs, width, height);
}

void AppleVideoHost::cbStateChanged(void* ctx, uint32_t surfaceId, uint32_t reloadGen,
                                    uint32_t sessionId, uint8_t state) noexcept {
  auto* self = static_cast<AppleVideoHost*>(ctx);
  if (self == nullptr || state > static_cast<uint8_t>(nv::hybrid::VideoPlaybackState::Failed)) {
    return;
  }
  const NvDirectEventSink s = self->loadSink();
  if (s.emit_fn == nullptr) return;
  (void)nv::hybrid::VideoHostRegistration::pushStateChanged(
      s, make_token(surfaceId, reloadGen), sessionId,
      static_cast<nv::hybrid::VideoPlaybackState>(state));
}

void AppleVideoHost::cbProgress(void* ctx, uint32_t surfaceId, uint32_t reloadGen,
                                uint32_t sessionId, uint64_t positionMs, uint64_t durationMs,
                                uint64_t bufferedMs) noexcept {
  auto* self = static_cast<AppleVideoHost*>(ctx);
  if (self == nullptr) return;
  const NvDirectEventSink s = self->loadSink();
  if (s.emit_fn == nullptr) return;
  (void)nv::hybrid::VideoHostRegistration::pushProgress(
      s, make_token(surfaceId, reloadGen), sessionId, positionMs, durationMs, bufferedMs);
}

void AppleVideoHost::cbEnded(void* ctx, uint32_t surfaceId, uint32_t reloadGen,
                             uint32_t sessionId) noexcept {
  auto* self = static_cast<AppleVideoHost*>(ctx);
  if (self == nullptr) return;
  const NvDirectEventSink s = self->loadSink();
  if (s.emit_fn == nullptr) return;
  (void)nv::hybrid::VideoHostRegistration::pushEnded(
      s, make_token(surfaceId, reloadGen), sessionId);
}

void AppleVideoHost::cbError(void* ctx, uint32_t surfaceId, uint32_t reloadGen, uint32_t sessionId,
                             int32_t code, const char* msgUtf8, size_t msgLen) noexcept {
  auto* self = static_cast<AppleVideoHost*>(ctx);
  if (self == nullptr) return;
  const NvDirectEventSink s = self->loadSink();
  if (s.emit_fn == nullptr) return;
  const std::string_view msg = (msgUtf8 != nullptr && msgLen > 0u)
                                   ? std::string_view(msgUtf8, msgLen)
                                   : std::string_view("Video playback failed");
  (void)nv::hybrid::VideoHostRegistration::pushError(
      s, make_token(surfaceId, reloadGen), sessionId, code, msg);
}

nv::hybrid::VideoCapabilities AppleVideoHost::capabilities(NvSurfaceToken /*surface*/) {
  nv::hybrid::VideoCapabilities caps{};
  nv_video_apple_capabilities(&caps.supported, &caps.supportsHardwareDecode,
                               &caps.supportsExternalTexture, &caps.supportsRateControl,
                               &caps.supportsPip);
  return caps;
}

uint32_t AppleVideoHost::createSession(NvSurfaceToken surface,
                                       const nv::hybrid::VideoPlayerConfig& config) {
  NvVideoAppleConfig raw{};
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
  throw_if_err(nv_video_apple_create_session(
                   requireRegistry(), surface.surface_id, surface.reload_gen, &raw, &sid),
               "Apple video createSession failed");
  return sid;
}

void AppleVideoHost::closeSession(NvSurfaceToken surface, uint32_t sessionId) {
  throw_if_err(
      nv_video_apple_close_session(requireRegistry(), surface.surface_id, surface.reload_gen, sessionId),
      "Apple video closeSession failed");
}

void AppleVideoHost::setSource(NvSurfaceToken surface, uint32_t sessionId,
                               std::string_view uri) {
  throw_if_err(nv_video_apple_set_source(
                   requireRegistry(), surface.surface_id, surface.reload_gen, sessionId, uri.data(), uri.size()),
               "Apple video setSource failed");
}

void AppleVideoHost::play(NvSurfaceToken surface, uint32_t sessionId) {
  throw_if_err(nv_video_apple_play(requireRegistry(), surface.surface_id, surface.reload_gen, sessionId),
               "Apple video play failed");
}

void AppleVideoHost::pause(NvSurfaceToken surface, uint32_t sessionId) {
  throw_if_err(nv_video_apple_pause(requireRegistry(), surface.surface_id, surface.reload_gen, sessionId),
               "Apple video pause failed");
}

void AppleVideoHost::seekMs(NvSurfaceToken surface, uint32_t sessionId, uint64_t positionMs) {
  throw_if_err(
      nv_video_apple_seek_ms(requireRegistry(), surface.surface_id, surface.reload_gen, sessionId, positionMs),
      "Apple video seekMs failed");
}

void AppleVideoHost::setVolume(NvSurfaceToken surface, uint32_t sessionId, float volume) {
  throw_if_err(
      nv_video_apple_set_volume(requireRegistry(), surface.surface_id, surface.reload_gen, sessionId, volume),
      "Apple video setVolume failed");
}

void AppleVideoHost::setMuted(NvSurfaceToken surface, uint32_t sessionId, bool muted) {
  throw_if_err(
      nv_video_apple_set_muted(requireRegistry(), surface.surface_id, surface.reload_gen, sessionId, muted),
      "Apple video setMuted failed");
}

void AppleVideoHost::setLooping(NvSurfaceToken surface, uint32_t sessionId, bool looping) {
  throw_if_err(
      nv_video_apple_set_looping(requireRegistry(), surface.surface_id, surface.reload_gen, sessionId, looping),
      "Apple video setLooping failed");
}

void AppleVideoHost::setPlaybackRate(NvSurfaceToken surface, uint32_t sessionId, float rate) {
  throw_if_err(nv_video_apple_set_playback_rate(
                   requireRegistry(), surface.surface_id, surface.reload_gen, sessionId, rate),
               "Apple video setPlaybackRate failed");
}

void AppleVideoHost::setAllowBackgroundAudio(NvSurfaceToken surface, uint32_t sessionId,
                                             bool allow) {
  throw_if_err(nv_video_apple_set_allow_background_audio(
                   requireRegistry(), surface.surface_id, surface.reload_gen, sessionId, allow),
               "Apple video setAllowBackgroundAudio failed");
}

void AppleVideoHost::setProgressIntervalMs(NvSurfaceToken surface, uint32_t sessionId,
                                           uint32_t intervalMs) {
  throw_if_err(nv_video_apple_set_progress_interval_ms(
                   requireRegistry(), surface.surface_id, surface.reload_gen, sessionId, intervalMs),
               "Apple video setProgressIntervalMs failed");
}

nv::hybrid::VideoPlaybackSnapshot AppleVideoHost::playbackState(NvSurfaceToken surface,
                                                                 uint32_t sessionId) {
  NvVideoAppleSnapshot raw{};
  throw_if_err(nv_video_apple_playback_state(
                   requireRegistry(), surface.surface_id, surface.reload_gen, sessionId, &raw),
               "Apple video playbackState failed");
  nv::hybrid::VideoPlaybackSnapshot out{};
  out.positionMs = raw.position_ms;
  out.durationMs = raw.duration_ms;
  out.bufferedMs = raw.buffered_ms;
  out.volume = raw.volume;
  out.playbackRate = raw.playback_rate;
  out.videoWidth = raw.video_width;
  out.videoHeight = raw.video_height;
  out.state = static_cast<nv::hybrid::VideoPlaybackState>(raw.state);
  out.muted = raw.muted;
  out.looping = raw.looping;
  out.allowBackgroundAudio = raw.allow_background_audio;
  out.reserved = 0u;
  return out;
}

void AppleVideoHost::onSurfaceTeardown(NvSurfaceToken surface) noexcept {
  if (auto* reg = registry_.load(std::memory_order_acquire); reg != nullptr) {
    nv_video_apple_on_surface_teardown(reg, surface.surface_id, surface.reload_gen);
  }
}

namespace {
struct VideoAppleDefaultState {
  std::mutex mu;
  std::shared_ptr<AppleVideoHost> host;
  std::shared_ptr<nv::host::LocalEventHub> hub;
};
VideoAppleDefaultState& default_video_state() {
  static auto* s = new VideoAppleDefaultState();
  return *s;
}
std::shared_ptr<AppleVideoHost> shared_default_video_host() {
  auto& st = default_video_state();
  std::lock_guard<std::mutex> lock(st.mu);
  if (!st.host) {
    st.host = std::make_shared<AppleVideoHost>();
    if (st.hub) st.host->setEventSink(st.hub->direct_event_sink());
  }
  return st.host;
}
struct VideoAppleAutoRegister {
  VideoAppleAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::VideoProvider>(
        nv::hybrid::VideoClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::VideoProvider> {
          return shared_default_video_host();
        });
    nv::host::ServiceRegistry::register_default_event_transport_factory(
        nv::hybrid::VideoClient::kServiceId,
        []() -> std::shared_ptr<nv::host::ServiceTransport> {
          auto& st = default_video_state();
          std::lock_guard<std::mutex> lock(st.mu);
          if (!st.hub) st.hub = std::make_shared<nv::host::LocalEventHub>();
          if (st.host) st.host->setEventSink(st.hub->direct_event_sink());
          return st.hub;
        });
  }
};
const VideoAppleAutoRegister g_video_apple_autoregister{};
}  // namespace

}  // namespace nv::video::apple

extern "C" void nv_video_apple_autoregister_anchor() noexcept {}
