// Internal Win32 Media Foundation (`mfplay.dll`) session, loader, and registry definitions
// shared by `Host.cpp` and `Callbacks.cpp`.
#pragma once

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
struct MfPlayLoaderRef {
  LONG refs = 1;
  HMODULE mod = nullptr;
  abi::MfpCreateMediaPlayerFn create_player = nullptr;
};

[[nodiscard]] MfPlayLoaderRef* acquire_mfplay_loader() noexcept;
void addref_loader(MfPlayLoaderRef* ref) noexcept;
void release_loader(MfPlayLoaderRef* ref) noexcept;
[[nodiscard]] std::wstring utf8_to_wide(std::string_view s);
[[nodiscard]] DWORD to_mf_aspect_mode(uint32_t fit) noexcept;
#endif

struct WinVideoSession {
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
  uint32_t fit = NV_VIDEO_RESIZE_MODE_CONTAIN;
  void* host_hwnd = nullptr;
#if defined(_WIN32)
  MfPlayLoaderRef* loader = nullptr;
  abi::IMFPMediaPlayer* player = nullptr;
  abi::IMFPMediaPlayerCallback* callback = nullptr;
  HANDLE timer_queue_timer = nullptr;
#endif
};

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
    for (auto& s : sessions_.take_all()) teardown_session(s);
  }

  nv::video_cxx::SessionTable<WinVideoSession> sessions_;

 private:
  mutable std::mutex sink_mu_;
  NvDirectEventSink sink_{nullptr, nullptr};
};

#if defined(_WIN32)
void query_player_metrics_locked(WinVideoSession& s) noexcept;
void sync_progress_timer_locked(WinVideoSession& s) noexcept;
void ensure_mfplay_player_locked(const std::shared_ptr<WinVideoSession>& s, HWND hwnd) noexcept;
#endif

}  // namespace nv::video_windows
