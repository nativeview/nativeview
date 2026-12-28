// Qt 6 Direct-FFI Video host leaf (`0x001C`, `surface_scoped = true`) backed by
// `QMediaPlayer` + `QAudioOutput` + `QVideoWidget` when available (`NV_HAS_QT_MULTIMEDIA == 1`),
// or honest `supported = false` / `NV_MOD_UNSUPPORTED` otherwise.
#pragma once

#include <nv/media_fit/placement.hpp>
#include <nv/video/VideoHybridSpec.generated.hpp>

#include <cstddef>
#include <cstdint>
#include <memory>
#include <string_view>

class QWidget;

namespace nv::video_qt {

class QtVideoRegistry;

[[nodiscard]] std::shared_ptr<QtVideoRegistry> shared_registry();
[[nodiscard]] std::shared_ptr<QtVideoRegistry> create_isolated_registry();

/// Attaches a session's `QVideoWidget` into `container` with the requested `VideoResizeMode`.
bool attach_session_widget(const std::shared_ptr<QtVideoRegistry>& registry, uint32_t session_id,
                           QWidget* container, uint32_t fit) noexcept;

/// Attaches/updates a session's `QVideoWidget` into `container` using shared `Framing`.
bool attach_session_widget(const std::shared_ptr<QtVideoRegistry>& registry, uint32_t session_id,
                           QWidget* container, const nv::media_fit::Framing& framing) noexcept;

/// Detaches a session's `QVideoWidget` from `container` without closing the session.
void detach_session_widget(const std::shared_ptr<QtVideoRegistry>& registry, uint32_t session_id,
                           QWidget* container) noexcept;

/// Qt 6 Direct-FFI Video host (`interface_id = 0x001C`, `surface_scoped = true`).
class QtVideoHost final : public nv::hybrid::VideoProvider {
 public:
  QtVideoHost();
  explicit QtVideoHost(std::shared_ptr<QtVideoRegistry> registry);
  ~QtVideoHost() override;

  QtVideoHost(const QtVideoHost&) = delete;
  QtVideoHost& operator=(const QtVideoHost&) = delete;

  [[nodiscard]] const std::shared_ptr<QtVideoRegistry>& registry() const noexcept {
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
  std::shared_ptr<QtVideoRegistry> registry_;
};

}  // namespace nv::video_qt
