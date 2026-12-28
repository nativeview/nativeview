// Internal Win32 Media Foundation (`mfplay.dll`) session, loader, and registry definitions
// shared by `Host.cpp` and `Callbacks.cpp`.
#pragma once

#include <nv/host/utf16.hpp>
#include <nv/video/helpers.hpp>
#include <nv/video/nv_video_tables.generated.h>
#include <nv/video/windows/host.hpp>

#if defined(_WIN32)
#include "mfplay_abi.hpp"
#endif

#include <atomic>
#include <cstring>
#include <memory>
#include <mutex>
#include <string>
#include <string_view>

namespace nv::video_windows {

#if defined(_WIN32)
constexpr UINT kMsgApplyPresentation = WM_APP + 0x41;

[[nodiscard]] abi::MfpCreateMediaPlayerFn get_mfplay_create_player() noexcept;
[[nodiscard]] DWORD to_mf_aspect_mode(const nv::media_fit::Framing& framing) noexcept;
void apply_mf_framing(abi::IMFPMediaPlayer* player, HWND parent_hwnd, HWND video_hwnd,
                      uint32_t nat_w, uint32_t nat_h,
                      const nv::media_fit::Framing& framing, bool is_attached) noexcept;
struct WinVideoSession;
void dispatch_presentation_update(const std::shared_ptr<WinVideoSession>& s,
                                  uint64_t expected_gen) noexcept;

struct PlayerMetrics {
  bool has_pos = false;
  uint64_t position_ms = 0u;
  bool has_dur = false;
  uint64_t duration_ms = 0u;
  bool has_size = false;
  uint32_t width = 0u;
  uint32_t height = 0u;
};
#endif

struct WinVideoSession {
  ~WinVideoSession() {
#if defined(_WIN32)
    delete timer_ctx;
    timer_ctx = nullptr;
#endif
  }

  uint32_t session_id = 0u;
  NvSurfaceToken owner{0u, 0u};
  std::weak_ptr<WinVideoRegistry> registry;
  std::atomic<bool> closed{false};
  std::mutex mu;
  nv::hybrid::VideoPlaybackSnapshot snapshot{};
  nv::video_cxx::ProgressThrottle progress_throttle{};
  std::string source_uri;
  bool autoplay = false;
  bool ready_emitted = false;
  bool pending_play = false;
  bool has_pending_seek = false;
  uint64_t pending_seek_ms = 0u;
  nv::media_fit::Framing framing{NV_IMAGE_FIT_CONTAIN};
  void* host_hwnd = nullptr;
  bool is_attached = false;
  std::atomic<uint64_t> attach_gen{0u};
#if defined(_WIN32)
  HWND bound_hwnd = nullptr;
  HWND video_hwnd = nullptr;
  bool creating_player = false;
  abi::IMFPMediaPlayer* player = nullptr;
  abi::IMFPMediaPlayerCallback* callback = nullptr;
  HANDLE timer_queue_timer = nullptr;
  std::weak_ptr<WinVideoSession>* timer_ctx = nullptr;
#endif
};

#if defined(_WIN32)
inline abi::IMFPMediaPlayer* addref_player_locked(WinVideoSession& s) noexcept {
  if (s.player != nullptr) s.player->lpVtbl->AddRef(s.player);
  return s.player;
}
#endif

class WinVideoRegistry : public std::enable_shared_from_this<WinVideoRegistry> {
 public:
  ~WinVideoRegistry() { teardown_all(); }

  void set_sink(NvDirectEventSink sink) noexcept {
    std::lock_guard<std::mutex> lock(sink_mu_);
    sink_ = sink;
  }

  [[nodiscard]] NvDirectEventSink sink() const noexcept {
    std::lock_guard<std::mutex> lock(sink_mu_);
    return sink_;
  }

  void teardown_session(const std::shared_ptr<WinVideoSession>& s) noexcept;

  void teardown_all() noexcept {
    nv::host::SessionRegistryOps::teardown_all(*this);
  }

  nv::video_cxx::SessionTable<WinVideoSession> sessions_;

 private:
  mutable std::mutex sink_mu_;
  NvDirectEventSink sink_{nullptr, nullptr};
};

#if defined(_WIN32)
[[nodiscard]] PlayerMetrics query_player_metrics_unlocked(abi::IMFPMediaPlayer* player) noexcept;
void apply_metrics_locked(WinVideoSession& s, const PlayerMetrics& m) noexcept;
void sync_progress_timer(const std::shared_ptr<WinVideoSession>& s) noexcept;
void ensure_mfplay_player(const std::shared_ptr<WinVideoSession>& s, HWND hwnd) noexcept;
#endif

}  // namespace nv::video_windows
