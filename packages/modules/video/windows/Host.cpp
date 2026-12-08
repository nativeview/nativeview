// Real Win32 Media Foundation (`mfplay.dll`) Direct-FFI Video host (`0x001C`,
// `surface_scoped = true`) using dynamic `LoadLibraryW(L"mfplay.dll")` + self-contained
// `IMFPMediaPlayer` COM vtables. On non-Win32 or when `mfplay.dll` is unavailable, honestly
// reports `supported == false` and returns `NV_MOD_UNSUPPORTED`.
#include "Internal.hpp"

#include <nv/video/validation.hpp>

#include <string>
#include <utility>

namespace nv::video_windows {

namespace hy = nv::hybrid;
namespace vid = nv::video_cxx;

void WinVideoRegistry::teardown_session(const std::shared_ptr<WinVideoSession>& s) noexcept {
  if (!s) return;
  s->closed.store(true, std::memory_order_release);
#if defined(_WIN32)
  HANDLE timer = nullptr;
  abi::IMFPMediaPlayer* player = nullptr;
  abi::IMFPMediaPlayerCallback* cb = nullptr;
  MfPlayLoaderRef* loader = nullptr;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    timer = std::exchange(s->timer_queue_timer, nullptr);
    player = std::exchange(s->player, nullptr);
    cb = std::exchange(s->callback, nullptr);
    loader = std::exchange(s->loader, nullptr);
    s->host_hwnd = nullptr;
  }
  if (timer != nullptr) {
    (void)::DeleteTimerQueueTimer(nullptr, timer, INVALID_HANDLE_VALUE);
  }
  if (player != nullptr) {
    (void)player->lpVtbl->Shutdown(player);
    player->lpVtbl->Release(player);
  }
  if (cb != nullptr) {
    cb->lpVtbl->Release(cb);
  }
  release_loader(loader);
#else
  std::lock_guard<std::mutex> lock(s->mu);
  s->host_hwnd = nullptr;
#endif
}

std::shared_ptr<WinVideoRegistry> shared_registry() {
  static auto* const kShared = new std::shared_ptr<WinVideoRegistry>(
      std::make_shared<WinVideoRegistry>());
  return *kShared;
}

std::shared_ptr<WinVideoRegistry> create_isolated_registry() {
  return std::make_shared<WinVideoRegistry>();
}

bool attach_session_hwnd(const std::shared_ptr<WinVideoRegistry>& registry, uint32_t session_id,
                         void* host_hwnd, uint32_t fit) noexcept {
  if (!registry || session_id == 0u || host_hwnd == nullptr) return false;
  auto s = registry->sessions_.find_any(session_id);
  if (!s) return false;
  std::lock_guard<std::mutex> lock(s->mu);
  s->host_hwnd = host_hwnd;
  s->fit = fit;
#if defined(_WIN32)
  HWND hwnd = static_cast<HWND>(host_hwnd);
  if (::IsWindow(hwnd)) {
    ensure_mfplay_player_locked(s, hwnd);
    if (s->player != nullptr) {
      (void)s->player->lpVtbl->SetAspectRatioMode(s->player, to_mf_aspect_mode(fit));
      (void)s->player->lpVtbl->UpdateVideo(s->player);
    }
  }
#endif
  return true;
}

void update_session_video(const std::shared_ptr<WinVideoRegistry>& registry, uint32_t session_id,
                          uint32_t fit) noexcept {
  if (!registry || session_id == 0u) return;
  auto s = registry->sessions_.find_any(session_id);
  if (!s) return;
  std::lock_guard<std::mutex> lock(s->mu);
  s->fit = fit;
#if defined(_WIN32)
  if (s->player != nullptr) {
    (void)s->player->lpVtbl->SetAspectRatioMode(s->player, to_mf_aspect_mode(fit));
    (void)s->player->lpVtbl->UpdateVideo(s->player);
  }
#endif
}

void detach_session_hwnd(const std::shared_ptr<WinVideoRegistry>& registry, uint32_t session_id,
                         void* host_hwnd) noexcept {
  if (!registry || session_id == 0u) return;
  auto s = registry->sessions_.find_any(session_id);
  if (!s) return;
  std::lock_guard<std::mutex> lock(s->mu);
  if (host_hwnd == nullptr || s->host_hwnd == host_hwnd) {
    s->host_hwnd = nullptr;
#if defined(_WIN32)
    if (!s->snapshot.allowBackgroundAudio && s->player != nullptr) {
      (void)s->player->lpVtbl->Pause(s->player);
    }
#endif
  }
}

size_t registry_session_count(const std::shared_ptr<WinVideoRegistry>& registry) noexcept {
  return registry ? registry->sessions_.count() : 0u;
}

WinVideoHost::WinVideoHost() : WinVideoHost(shared_registry()) {}

WinVideoHost::WinVideoHost(std::shared_ptr<WinVideoRegistry> registry)
    : registry_(registry ? std::move(registry) : create_isolated_registry()) {}

WinVideoHost::~WinVideoHost() { set_event_sink(NvDirectEventSink{nullptr, nullptr}); }

void WinVideoHost::set_event_sink(NvDirectEventSink sink) noexcept {
  if (registry_) registry_->set_sink(sink);
}

hy::VideoCapabilities WinVideoHost::capabilities(NvSurfaceToken) {
#if defined(_WIN32)
  if (MfPlayLoaderRef* loader = acquire_mfplay_loader(); loader != nullptr) {
    release_loader(loader);
    return vid::make_supported_capabilities(true, false, true, false);
  }
#endif
  return vid::make_unsupported_capabilities();
}

uint32_t WinVideoHost::createSession(NvSurfaceToken surface, const hy::VideoPlayerConfig& config) {
  const auto vc = vid::validate_config_or_throw(config);
#if defined(_WIN32)
  MfPlayLoaderRef* loader = acquire_mfplay_loader();
  if (loader == nullptr) {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED,
                                "mfplay.dll (Media Foundation) is not available on this host");
  }
  auto s = std::make_shared<WinVideoSession>();
  s->registry = registry_;
  s->loader = loader;
  s->source_uri = vc.source_uri;
  s->autoplay = config.autoplay;
  s->snapshot = vid::make_initial_snapshot(config, vc.volume, vc.playback_rate);
  s->progress_throttle.set_interval(config.progressIntervalMs);
  return registry_->sessions_.insert(surface, std::move(s));
#else
  (void)surface;
  (void)vc;
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED,
                              "mfplay.dll (Media Foundation) is only available on Windows");
#endif
}

void WinVideoHost::closeSession(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.take_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  registry_->teardown_session(s);
}

void WinVideoHost::setSource(NvSurfaceToken surface, uint32_t sessionId, std::string_view uri) {
  const std::string clean = vid::validate_uri_or_throw(uri);
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  std::lock_guard<std::mutex> lock(s->mu);
  s->source_uri = clean;
  s->ready_emitted = false;
  s->snapshot.positionMs = 0u;
  s->snapshot.durationMs = 0u;
  s->snapshot.bufferedMs = 0u;
  s->snapshot.videoWidth = 0u;
  s->snapshot.videoHeight = 0u;
  s->snapshot.state = hy::VideoPlaybackState::Loading;
#if defined(_WIN32)
  if (s->player != nullptr) {
    const std::wstring wuri = utf8_to_wide(clean);
    (void)s->player->lpVtbl->CreateMediaItemFromURL(s->player, wuri.c_str(), FALSE, 0u, nullptr);
  }
#endif
}

void WinVideoHost::play(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  std::lock_guard<std::mutex> lock(s->mu);
#if defined(_WIN32)
  if (s->player != nullptr) (void)s->player->lpVtbl->Play(s->player);
#endif
}

void WinVideoHost::pause(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  std::lock_guard<std::mutex> lock(s->mu);
#if defined(_WIN32)
  if (s->player != nullptr) (void)s->player->lpVtbl->Pause(s->player);
#endif
}

void WinVideoHost::seekMs(NvSurfaceToken surface, uint32_t sessionId, uint64_t positionMs) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  std::lock_guard<std::mutex> lock(s->mu);
  s->snapshot.positionMs = positionMs;
#if defined(_WIN32)
  if (s->player != nullptr) {
    PROPVARIANT pv;
    ::PropVariantInit(&pv);
    pv.vt = VT_I8;
    pv.hVal.QuadPart = vid::ms_to_clamped_hns(positionMs);
    (void)s->player->lpVtbl->SetPosition(s->player, abi::kMfpPositionType100Ns, &pv);
  }
#endif
}

void WinVideoHost::setVolume(NvSurfaceToken surface, uint32_t sessionId, float volume) {
  const float clamped = vid::validate_volume_or_throw(volume);
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  std::lock_guard<std::mutex> lock(s->mu);
  s->snapshot.volume = clamped;
#if defined(_WIN32)
  if (s->player != nullptr) (void)s->player->lpVtbl->SetVolume(s->player, clamped);
#endif
}

void WinVideoHost::setMuted(NvSurfaceToken surface, uint32_t sessionId, bool muted) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  std::lock_guard<std::mutex> lock(s->mu);
  s->snapshot.muted = muted;
#if defined(_WIN32)
  if (s->player != nullptr) (void)s->player->lpVtbl->SetMute(s->player, muted ? TRUE : FALSE);
#endif
}

void WinVideoHost::setLooping(NvSurfaceToken surface, uint32_t sessionId, bool looping) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  std::lock_guard<std::mutex> lock(s->mu);
  s->snapshot.looping = looping;
}

void WinVideoHost::setPlaybackRate(NvSurfaceToken surface, uint32_t sessionId, float rate) {
  const float clamped = vid::validate_rate_or_throw(rate);
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  std::lock_guard<std::mutex> lock(s->mu);
  s->snapshot.playbackRate = clamped;
#if defined(_WIN32)
  if (s->player != nullptr) (void)s->player->lpVtbl->SetRate(s->player, clamped);
#endif
}

void WinVideoHost::setAllowBackgroundAudio(NvSurfaceToken surface, uint32_t sessionId, bool allow) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  std::lock_guard<std::mutex> lock(s->mu);
  s->snapshot.allowBackgroundAudio = allow;
}

void WinVideoHost::setProgressIntervalMs(NvSurfaceToken surface, uint32_t sessionId,
                                         uint32_t intervalMs) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  std::lock_guard<std::mutex> lock(s->mu);
  s->progress_throttle.set_interval(intervalMs);
#if defined(_WIN32)
  sync_progress_timer_locked(*s);
#endif
}

hy::VideoPlaybackSnapshot WinVideoHost::playbackState(NvSurfaceToken surface, uint32_t sessionId) {
  auto s = registry_->sessions_.find_for_surface(surface, sessionId);
  if (!s) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "Video session not found");
  std::lock_guard<std::mutex> lock(s->mu);
#if defined(_WIN32)
  query_player_metrics_locked(*s);
#endif
  return s->snapshot;
}

void WinVideoHost::onSurfaceTeardown(NvSurfaceToken surface) noexcept {
  if (!registry_) return;
  for (auto& s : registry_->sessions_.take_by_surface(surface)) {
    registry_->teardown_session(s);
  }
}

}  // namespace nv::video_windows
