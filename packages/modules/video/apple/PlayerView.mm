#import <nv/video/apple/player_view.h>

#if !TARGET_OS_WATCH

#include <nv/host/bound_table.hpp>
#include <nv/video/nv_video_tables.generated.h>

static_assert(NV_APPLE_VIDEO_FIT_CONTAIN == NV_VIDEO_RESIZE_MODE_CONTAIN, "Video fit mismatch");
static_assert(NV_APPLE_VIDEO_FIT_COVER == NV_VIDEO_RESIZE_MODE_COVER, "Video fit mismatch");
static_assert(NV_APPLE_VIDEO_FIT_FILL == NV_VIDEO_RESIZE_MODE_FILL, "Video fit mismatch");
static_assert(NV_APPLE_VIDEO_FIT_NONE == NV_VIDEO_RESIZE_MODE_NONE, "Video fit mismatch");
static_assert(NV_APPLE_VIDEO_FIT_SCALE_DOWN == NV_VIDEO_RESIZE_MODE_SCALE_DOWN, "Video fit mismatch");

namespace nv::video::apple {

bool is_safe_apple_media_uri(std::string_view uri) noexcept {
  return nv_apple_video_is_safe_media_uri(uri.data(), uri.size());
}

uint64_t seconds_to_clamped_ms(double sec) noexcept {
  return nv_apple_video_seconds_to_clamped_ms(sec);
}

namespace {

class VideoTablePlugin final : public nv::apple::NativeViewComponent {
 public:
  explicit VideoTablePlugin(NvVideoAppleRegistryRef _Nullable registry) noexcept
      : registry_(registry != nullptr ? registry : nv_video_apple_shared_registry()) {
    nv_video_apple_registry_retain(registry_);
  }

  ~VideoTablePlugin() override {
    nv_video_apple_registry_release(registry_);
    registry_ = nullptr;
  }

  uint64_t table_key() const noexcept override { return NV_TABLE_VIDEO_PLAYER_KEY; }

  void bind(const nv::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NV_TABLE_VIDEO_PLAYER_DESC);
  }

  NvPlatformView *_Nullable create_view(const nv::apple::TablePluginContext &ctx) override {
    (void)ctx;
    return [[NvAppleVideoPlayerView alloc] initWithFrame:CGRectZero registry:registry_];
  }

  void update_view(NvPlatformView *_Nonnull view,
                   const nv::apple::TablePluginContext &ctx) override {
    if (![view isKindOfClass:[NvAppleVideoPlayerView class]]) return;
    NvAppleVideoPlayerView *playerView = (NvAppleVideoPlayerView *)view;
    const nv::host::RowRef row = table_.at(ctx.node_index);
    const uint32_t sessionId = row.bits(NV_TABLE_VIDEO_PLAYER_SESSION_ID);
    const uint32_t rawFit = row.bits(NV_TABLE_VIDEO_PLAYER_FIT);
    const NvAppleVideoResizeMode fit =
        (rawFit <= NV_APPLE_VIDEO_FIT_SCALE_DOWN)
            ? static_cast<NvAppleVideoResizeMode>(rawFit)
            : NV_APPLE_VIDEO_FIT_CONTAIN;
    const NvAppleVideoFraming framing{
        fit,
        row.f32(NV_TABLE_VIDEO_PLAYER_POSITION_X),
        row.f32(NV_TABLE_VIDEO_PLAYER_POSITION_Y),
        row.f32(NV_TABLE_VIDEO_PLAYER_VIEW_X),
        row.f32(NV_TABLE_VIDEO_PLAYER_VIEW_Y),
        row.f32(NV_TABLE_VIDEO_PLAYER_VIEW_W),
        row.f32(NV_TABLE_VIDEO_PLAYER_VIEW_H),
    };
    const BOOL controls = row.boolean(NV_TABLE_VIDEO_PLAYER_CONTROLS) ? YES : NO;
    const BOOL pip = row.boolean(NV_TABLE_VIDEO_PLAYER_PIP) ? YES : NO;
    const uint32_t pipGen = row.bits(NV_TABLE_VIDEO_PLAYER_PIP_REQUEST_GEN);
    [playerView attachSessionId:sessionId framing:framing controls:controls pip:pip pipRequestGen:pipGen];
    const uint32_t sampling = row.bits(NV_TABLE_VIDEO_PLAYER_SAMPLING);
    CALayer *layer = playerView.nvPlayerLayer;
    if (layer != nil) {
      if (sampling == NV_IMAGE_SAMPLING_NEAREST) {
        layer.minificationFilter = kCAFilterNearest;
        layer.magnificationFilter = kCAFilterNearest;
      } else if (sampling == NV_IMAGE_SAMPLING_LINEAR) {
        layer.minificationFilter = kCAFilterLinear;
        layer.magnificationFilter = kCAFilterLinear;
      } else {
        layer.minificationFilter = kCAFilterTrilinear;
        layer.magnificationFilter = kCAFilterLinear;
      }
    }
  }

  void destroy_view(NvPlatformView *_Nonnull view, uint32_t node_id) override {
    (void)node_id;
    if ([view isKindOfClass:[NvAppleVideoPlayerView class]]) {
      [(NvAppleVideoPlayerView *)view detachSession];
    }
  }

 private:
  NvVideoAppleRegistryRef _Nullable registry_;
  nv::host::BoundTable table_;
};

}  // namespace

std::shared_ptr<nv::apple::NativeViewComponent> make_video_table_plugin(
    NvVideoAppleRegistryRef _Nullable registry) {
  return std::make_shared<VideoTablePlugin>(registry);
}

}  // namespace nv::video::apple

#endif
