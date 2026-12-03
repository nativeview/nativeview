#import "NveAppleVideoPlayerView.h"

#if !TARGET_OS_WATCH

#include <nve/host/bound_table.hpp>
#include <nve/video/nve_video_tables.generated.h>

static_assert(NVE_APPLE_VIDEO_FIT_CONTAIN == NVE_VIDEO_RESIZE_MODE_CONTAIN, "Video fit mismatch");
static_assert(NVE_APPLE_VIDEO_FIT_COVER == NVE_VIDEO_RESIZE_MODE_COVER, "Video fit mismatch");
static_assert(NVE_APPLE_VIDEO_FIT_FILL == NVE_VIDEO_RESIZE_MODE_FILL, "Video fit mismatch");

namespace nve::video::apple {

bool is_safe_apple_media_uri(std::string_view uri) noexcept {
  return nve_apple_video_is_safe_media_uri(uri.data(), uri.size());
}

uint64_t seconds_to_clamped_ms(double sec) noexcept {
  return nve_apple_video_seconds_to_clamped_ms(sec);
}

namespace {

class VideoTablePlugin final : public nve::apple::TablePlugin {
 public:
  explicit VideoTablePlugin(NveVideoAppleRegistryRef _Nullable registry) noexcept
      : registry_(registry != nullptr ? registry : nve_video_apple_shared_registry()) {
    nve_video_apple_registry_retain(registry_);
  }

  ~VideoTablePlugin() override {
    nve_video_apple_registry_release(registry_);
    registry_ = nullptr;
  }

  uint64_t table_key() const noexcept override { return NVE_TABLE_VIDEO_PLAYER_KEY; }

  void bind(const nve::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NVE_TABLE_VIDEO_PLAYER_DESC);
  }

  bool matches(uint32_t node_index) const noexcept override { return table_.has(node_index); }

  NvePlatformView *_Nullable create_view(const nve::apple::TablePluginContext &ctx) override {
    (void)ctx;
    return [[NveAppleVideoPlayerView alloc] initWithFrame:CGRectZero registry:registry_];
  }

  void update_view(NvePlatformView *_Nonnull view,
                   const nve::apple::TablePluginContext &ctx) override {
    if (![view isKindOfClass:[NveAppleVideoPlayerView class]]) return;
    NveAppleVideoPlayerView *playerView = (NveAppleVideoPlayerView *)view;
    const nve::host::RowRef row = table_.at(ctx.node_index);
    const uint32_t sessionId = row.bits(NVE_TABLE_VIDEO_PLAYER_SESSION_ID);
    const uint32_t rawFit = row.bits(NVE_TABLE_VIDEO_PLAYER_FIT);
    const NveAppleVideoResizeMode fit =
        (rawFit <= NVE_APPLE_VIDEO_FIT_FILL)
            ? static_cast<NveAppleVideoResizeMode>(rawFit)
            : NVE_APPLE_VIDEO_FIT_CONTAIN;
    const BOOL controls = row.boolean(NVE_TABLE_VIDEO_PLAYER_CONTROLS) ? YES : NO;
    [playerView attachSessionId:sessionId fit:fit controls:controls];
    const uint32_t sampling = row.bits(NVE_TABLE_VIDEO_PLAYER_SAMPLING);
    CALayer *layer = playerView.nvePlayerLayer;
    if (layer != nil) {
      if (sampling == NVE_IMAGE_SAMPLING_NEAREST) {
        layer.minificationFilter = kCAFilterNearest;
        layer.magnificationFilter = kCAFilterNearest;
      } else if (sampling == NVE_IMAGE_SAMPLING_LINEAR) {
        layer.minificationFilter = kCAFilterLinear;
        layer.magnificationFilter = kCAFilterLinear;
      } else {
        layer.minificationFilter = kCAFilterTrilinear;
        layer.magnificationFilter = kCAFilterLinear;
      }
    }
  }

  void destroy_view(NvePlatformView *_Nonnull view, uint32_t node_id) override {
    (void)node_id;
    if ([view isKindOfClass:[NveAppleVideoPlayerView class]]) {
      [(NveAppleVideoPlayerView *)view detachSession];
    }
  }

 private:
  NveVideoAppleRegistryRef _Nullable registry_;
  nve::host::BoundTable table_;
};

}  // namespace

std::shared_ptr<nve::apple::TablePlugin> make_video_table_plugin(
    NveVideoAppleRegistryRef _Nullable registry) {
  return std::make_shared<VideoTablePlugin>(registry);
}

}  // namespace nve::video::apple

#endif
