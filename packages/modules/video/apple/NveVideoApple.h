#pragma once

#include <nve/video/VideoHybridSpec.generated.hpp>

#include <mutex>

struct NveVideoAppleRegistryOpaque;
typedef struct NveVideoAppleRegistryOpaque* NveVideoAppleRegistryRef;

namespace nve::video::apple {

/// Apple (macOS & iOS `AVFoundation`) Direct-FFI Video host leaf (`interface_id = 0x001C`,
/// `surface_scoped = true`) backed by `NveVideoAppleCore` (`nve_video_apple_core.{h,m}`).
class AppleVideoHost final : public nve::hybrid::HybridVideoHost {
 public:
  explicit AppleVideoHost(NveVideoAppleRegistryRef registry = nullptr) noexcept;
  explicit AppleVideoHost(bool isolated) noexcept;
  ~AppleVideoHost() override;

  AppleVideoHost(const AppleVideoHost&) = delete;
  AppleVideoHost& operator=(const AppleVideoHost&) = delete;

  void setEventSink(NveDirectEventSink sink) noexcept;
  NveVideoAppleRegistryRef registry() const noexcept { return registry_; }

  nve::hybrid::VideoCapabilities capabilities(NveSurfaceToken surface) override;
  uint32_t createSession(NveSurfaceToken surface,
                         const nve::hybrid::VideoPlayerConfig& config) override;
  void closeSession(NveSurfaceToken surface, uint32_t sessionId) override;
  void setSource(NveSurfaceToken surface, uint32_t sessionId, std::string_view uri) override;
  void play(NveSurfaceToken surface, uint32_t sessionId) override;
  void pause(NveSurfaceToken surface, uint32_t sessionId) override;
  void seekMs(NveSurfaceToken surface, uint32_t sessionId, uint64_t positionMs) override;
  void setVolume(NveSurfaceToken surface, uint32_t sessionId, float volume) override;
  void setMuted(NveSurfaceToken surface, uint32_t sessionId, bool muted) override;
  void setLooping(NveSurfaceToken surface, uint32_t sessionId, bool looping) override;
  void setPlaybackRate(NveSurfaceToken surface, uint32_t sessionId, float rate) override;
  void setAllowBackgroundAudio(NveSurfaceToken surface, uint32_t sessionId, bool allow) override;
  void setProgressIntervalMs(NveSurfaceToken surface,
                             uint32_t sessionId,
                             uint32_t intervalMs) override;
  nve::hybrid::VideoPlaybackSnapshot playbackState(NveSurfaceToken surface,
                                                   uint32_t sessionId) override;
  void onSurfaceTeardown(NveSurfaceToken surface) noexcept override;

 private:
  NveDirectEventSink loadSink() const noexcept;

  static void cbReady(void* ctx, uint32_t surfaceId, uint32_t reloadGen, uint32_t sessionId,
                      uint64_t durationMs, uint32_t width, uint32_t height) noexcept;
  static void cbStateChanged(void* ctx, uint32_t surfaceId, uint32_t reloadGen,
                             uint32_t sessionId, uint8_t state) noexcept;
  static void cbProgress(void* ctx, uint32_t surfaceId, uint32_t reloadGen, uint32_t sessionId,
                         uint64_t positionMs, uint64_t durationMs, uint64_t bufferedMs) noexcept;
  static void cbEnded(void* ctx, uint32_t surfaceId, uint32_t reloadGen,
                      uint32_t sessionId) noexcept;
  static void cbError(void* ctx, uint32_t surfaceId, uint32_t reloadGen, uint32_t sessionId,
                      int32_t code, const char* msgUtf8, size_t msgLen) noexcept;

  NveVideoAppleRegistryRef registry_;
  bool owns_registry_{false};
  mutable std::mutex sink_mu_;
  NveDirectEventSink sink_{nullptr, nullptr};
};

}  // namespace nve::video::apple
