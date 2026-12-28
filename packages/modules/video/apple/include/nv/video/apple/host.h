#pragma once

#include <nv/video/VideoHybridSpec.generated.hpp>

#include <atomic>
#include <mutex>

struct NvVideoAppleRegistryOpaque;
typedef struct NvVideoAppleRegistryOpaque* NvVideoAppleRegistryRef;

namespace nv::video::apple {

/// Apple (macOS & iOS `AVFoundation`) Direct-FFI Video host leaf (`interface_id = 0x001C`,
/// `surface_scoped = true`) backed by `NativeViewVideoAppleCore` (`nv_video_apple_core.{h,m}`).
class AppleVideoHost final : public nv::hybrid::VideoProvider {
 public:
  explicit AppleVideoHost(NvVideoAppleRegistryRef registry = nullptr) noexcept;
  explicit AppleVideoHost(bool isolated) noexcept;
  ~AppleVideoHost() override;

  AppleVideoHost(const AppleVideoHost&) = delete;
  AppleVideoHost& operator=(const AppleVideoHost&) = delete;

  void setEventSink(NvDirectEventSink sink) noexcept;
  NvVideoAppleRegistryRef registry() const noexcept;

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
  void setProgressIntervalMs(NvSurfaceToken surface,
                             uint32_t sessionId,
                             uint32_t intervalMs) override;
  nv::hybrid::VideoPlaybackSnapshot playbackState(NvSurfaceToken surface,
                                                   uint32_t sessionId) override;
  void onSurfaceTeardown(NvSurfaceToken surface) noexcept override;

 private:
  NvVideoAppleRegistryRef ensureRegistry() const noexcept;
  NvVideoAppleRegistryRef requireRegistry() const;
  void bindCallbacks(NvVideoAppleRegistryRef reg, NvDirectEventSink sink) noexcept;
  NvDirectEventSink loadSink() const noexcept;

  template <typename Fn>
  static void emitWithSink(void* ctx, Fn&& fn) noexcept {
    auto* self = static_cast<AppleVideoHost*>(ctx);
    if (self == nullptr) return;
    const NvDirectEventSink s = self->loadSink();
    if (s.emit_fn == nullptr) return;
    fn(s);
  }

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
  static void cbPipChanged(void* ctx, uint32_t surfaceId, uint32_t reloadGen, uint32_t sessionId,
                           bool active, bool rejected, uint32_t requestGen) noexcept;

  mutable std::mutex init_mu_;
  mutable std::atomic<NvVideoAppleRegistryRef> registry_{nullptr};
  bool destroyed_{false};
  bool owns_registry_{false};
  mutable std::mutex sink_mu_;
  NvDirectEventSink sink_{nullptr, nullptr};
};

}  // namespace nv::video::apple
