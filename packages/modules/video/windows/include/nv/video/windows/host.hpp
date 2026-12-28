// Windows Direct-FFI Video host leaf (`0x001C`, `surface_scoped = true`) backed by dynamic
// `mfplay.dll` + self-contained `IMFPMediaPlayer` COM vtables (zero MSVC-only header dependency;
// compiles cleanly under MinGW-w64 GCC 16 `-Wall -Wextra -Werror`, MSVC, and portably on
// macOS/Linux with honest `supported = false`).
#pragma once

#include <nv/media_fit/placement.hpp>
#include <nv/video/VideoHybridSpec.generated.hpp>

#include <cstddef>
#include <cstdint>
#include <memory>
#include <string_view>

namespace nv::video_windows {

class WinVideoRegistry;

[[nodiscard]] std::shared_ptr<WinVideoRegistry> shared_registry();
[[nodiscard]] std::shared_ptr<WinVideoRegistry> create_isolated_registry();

/// Attaches a session's MFPlay renderer onto child `host_hwnd` (opaque `HWND` as `void*`).
bool attach_session_hwnd(const std::shared_ptr<WinVideoRegistry>& registry, uint32_t session_id,
                         void* host_hwnd, uint32_t fit) noexcept;
bool attach_session_hwnd(const std::shared_ptr<WinVideoRegistry>& registry, uint32_t session_id,
                         void* host_hwnd, const nv::media_fit::Framing& framing) noexcept;

/// Triggers `IMFPMediaPlayer::UpdateVideo()` and framing/aspect-ratio sync after resize/fit updates.
void update_session_video(const std::shared_ptr<WinVideoRegistry>& registry, uint32_t session_id,
                          uint32_t fit) noexcept;
void update_session_video(const std::shared_ptr<WinVideoRegistry>& registry, uint32_t session_id,
                          const nv::media_fit::Framing& framing) noexcept;

/// Detaches a session from `host_hwnd` (pausing if `allow_background_audio == false`).
void detach_session_hwnd(const std::shared_ptr<WinVideoRegistry>& registry, uint32_t session_id,
                         void* host_hwnd) noexcept;

/// Returns true iff `session_id` has an instantiated live COM `IMFPMediaPlayer` instance.
[[nodiscard]] bool session_has_live_player(const std::shared_ptr<WinVideoRegistry>& registry,
                                           uint32_t session_id) noexcept;

/// Windows Direct-FFI Video host (`interface_id = 0x001C`, `surface_scoped = true`).
class WinVideoHost final : public nv::hybrid::VideoProvider {
 public:
  WinVideoHost();
  explicit WinVideoHost(std::shared_ptr<WinVideoRegistry> registry);
  ~WinVideoHost() override;

  WinVideoHost(const WinVideoHost&) = delete;
  WinVideoHost& operator=(const WinVideoHost&) = delete;

  [[nodiscard]] const std::shared_ptr<WinVideoRegistry>& registry() const noexcept {
    return registry_;
  }

  /// Number of live sessions in this host\'s registry.
  [[nodiscard]] size_t sessionCount() const noexcept;

  void set_event_sink(NvDirectEventSink sink) noexcept;

  nv::hybrid::VideoCapabilities capabilities(NvSurfaceToken surface) override;
  uint32_t createSession(NvSurfaceToken surface,
                         const nv::hybrid::VideoPlayerConfig& config) override;
  void closeSession(NvSurfaceToken surface, uint32_t sessionId) override;
  void setSource(NvSurfaceToken surface, uint32_t sessionId, std::string_view uri) override;
  void play(NvSurfaceToken surface, uint32_t sessionId) override;
  void pause(NvSurfaceToken surface, uint32_t sessionId) override;
  void seekMs(NvSurfaceToken surface, uint32_t sessionId, uint64_t positionMs) override;
  void setVolume(NvSurfaceToken surface, uint32_t sessionId, float volume) override;
  void setMuted(NvSurfaceToken surface, uint32_t sessionId, bool muted) override;
  void setLooping(NvSurfaceToken surface, uint32_t sessionId, bool looping) override;
  void setPlaybackRate(NvSurfaceToken surface, uint32_t sessionId, float rate) override;
  void setAllowBackgroundAudio(NvSurfaceToken surface, uint32_t sessionId, bool allow) override;
  void setProgressIntervalMs(NvSurfaceToken surface, uint32_t sessionId,
                             uint32_t intervalMs) override;
  nv::hybrid::VideoPlaybackSnapshot playbackState(NvSurfaceToken surface,
                                                   uint32_t sessionId) override;
  void onSurfaceTeardown(NvSurfaceToken surface) noexcept override;

 private:
  std::shared_ptr<WinVideoRegistry> registry_;
};

}  // namespace nv::video_windows
