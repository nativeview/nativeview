#include <nv/video/VideoHybridSpec.generated.hpp>

#include <cassert>
#include <iostream>
#include <memory>

namespace {

class ExampleVideoProvider final : public nv::hybrid::VideoProvider {
 public:
  nv::hybrid::VideoPlaybackSnapshot snap{};

  nv::hybrid::VideoCapabilities capabilities(NvSurfaceToken) override {
    return nv::hybrid::VideoCapabilities{true, true, false, true, false, 0u, 0u, 0u};
  }
  uint32_t createSession(NvSurfaceToken, const nv::hybrid::VideoPlayerConfig& cfg) override {
    snap.volume = cfg.volume;
    snap.playbackRate = cfg.playbackRate == 0.0f ? 1.0f : cfg.playbackRate;
    snap.muted = cfg.muted;
    snap.state = nv::hybrid::VideoPlaybackState::Ready;
    return 1u;
  }
  void closeSession(NvSurfaceToken, uint32_t) override {}
  void setSource(NvSurfaceToken, uint32_t, std::string_view) override {}
  void play(NvSurfaceToken, uint32_t) override { snap.state = nv::hybrid::VideoPlaybackState::Playing; }
  void pause(NvSurfaceToken, uint32_t) override { snap.state = nv::hybrid::VideoPlaybackState::Paused; }
  void seekMs(NvSurfaceToken, uint32_t, uint64_t pos) override { snap.positionMs = pos; }
  void setVolume(NvSurfaceToken, uint32_t, float v) override { snap.volume = v; }
  void setMuted(NvSurfaceToken, uint32_t, bool m) override { snap.muted = m; }
  void setLooping(NvSurfaceToken, uint32_t, bool l) override { snap.looping = l; }
  void setPlaybackRate(NvSurfaceToken, uint32_t, float r) override { snap.playbackRate = r; }
  void setAllowBackgroundAudio(NvSurfaceToken, uint32_t, bool a) override { snap.allowBackgroundAudio = a; }
  void setProgressIntervalMs(NvSurfaceToken, uint32_t, uint32_t) override {}
  nv::hybrid::VideoPlaybackSnapshot playbackState(NvSurfaceToken, uint32_t) override { return snap; }
};

}  // namespace

int main() {
  auto provider = std::make_shared<ExampleVideoProvider>();
  nv::host::ServiceRegistry::register_provider(nv::hybrid::VideoClient::kServiceId, provider);

  // #region quickstart
  nv::hybrid::VideoClient video;

  nv::hybrid::VideoPlayerConfig cfg{};
  cfg.sourceUri = "https://example.com/clip.mp4";
  cfg.volume = 0.8f;
  cfg.playbackRate = 1.0f;
  cfg.progressIntervalMs = 250u;

  auto sid = video.create_session(cfg);
  if (sid.has_value()) {
    (void)video.play(*sid);
    (void)video.seek_ms(*sid, 15000u);
    auto snap = video.playback_state(*sid);
    (void)video.close_session(*sid);
    (void)snap;
  }
  // #endregion quickstart

  assert(sid.has_value() && provider->snap.state == nv::hybrid::VideoPlaybackState::Playing);
  assert(provider->snap.positionMs == 15000u);
  nv::host::ServiceRegistry::unregister_provider(nv::hybrid::VideoClient::kServiceId);
  std::cout << "C++ VideoClient example passed\n";
  return 0;
}
