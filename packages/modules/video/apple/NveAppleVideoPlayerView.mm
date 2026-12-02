#import "NveAppleVideoPlayerView.h"

#if !TARGET_OS_WATCH

#import "NveAppleComponentHost.h"

#include <nve/host/bound_table.hpp>
#include <nve/video/nve_video_tables.generated.h>

#include <bit>
#include <cmath>
#include <cstring>

static_assert(std::endian::native == std::endian::little, "Video command payloads require little-endian layout");
static_assert(NVE_APPLE_VIDEO_EVENT_MASK_READY == NVE_VIDEO_PLAYER_EVENT_SET_READY, "Video mask mismatch");
static_assert(NVE_APPLE_VIDEO_EVENT_MASK_PROGRESS == NVE_VIDEO_PLAYER_EVENT_SET_PROGRESS, "Video mask mismatch");
static_assert(NVE_APPLE_VIDEO_EVENT_MASK_ENDED == NVE_VIDEO_PLAYER_EVENT_SET_ENDED, "Video mask mismatch");
static_assert(NVE_APPLE_VIDEO_EVENT_MASK_ERROR == NVE_VIDEO_PLAYER_EVENT_SET_ERROR, "Video mask mismatch");

namespace nve::video::apple {

bool is_safe_apple_media_uri(std::string_view uri) noexcept {
  return nve_apple_video_is_safe_media_uri(uri.data(), uri.size());
}

uint64_t seconds_to_clamped_ms(double sec) noexcept {
  return nve_apple_video_seconds_to_clamped_ms(sec);
}

std::optional<VideoPlayerCommand> decode_video_command(uint32_t op,
                                                       std::span<const uint8_t> payload) noexcept {
  VideoPlayerCommand cmd{};
  switch (op) {
    case static_cast<uint32_t>(VideoPlayerCommandKind::Play):
      if (!payload.empty()) return std::nullopt;
      cmd.kind = VideoPlayerCommandKind::Play;
      return cmd;
    case static_cast<uint32_t>(VideoPlayerCommandKind::Pause):
      if (!payload.empty()) return std::nullopt;
      cmd.kind = VideoPlayerCommandKind::Pause;
      return cmd;
    case static_cast<uint32_t>(VideoPlayerCommandKind::SeekMs): {
      if (payload.size() != sizeof(uint64_t)) return std::nullopt;
      uint64_t ms = 0u;
      std::memcpy(&ms, payload.data(), sizeof(ms));
      cmd.kind = VideoPlayerCommandKind::SeekMs;
      cmd.seek_ms = ms;
      return cmd;
    }
    case static_cast<uint32_t>(VideoPlayerCommandKind::SetVolume): {
      if (payload.size() != sizeof(float)) return std::nullopt;
      float vol = 0.0f;
      std::memcpy(&vol, payload.data(), sizeof(vol));
      if (!std::isfinite(vol)) return std::nullopt;
      cmd.kind = VideoPlayerCommandKind::SetVolume;
      cmd.volume = vol;
      return cmd;
    }
    default:
      return std::nullopt;
  }
}

}  // namespace nve::video::apple

@implementation NveAppleVideoPlayerView (NveCxxBridge)

- (void)configureEventHost:(nullable NveAppleComponentHost *)host
                    nodeId:(uint32_t)nodeId
                 eventMask:(uint32_t)eventMask {
  if (host == nil || nodeId == 0u || eventMask == 0u) {
    [self configureEventMask:eventMask handler:nil];
    return;
  }
  __weak NveAppleComponentHost *weakHost = host;
  [self configureEventMask:eventMask
                   handler:^(uint32_t eventId, uint64_t posMs, uint64_t durMs, NSString * _Nullable errorText) {
                     NveAppleComponentHost *strongHost = weakHost;
                     if (strongHost == nil) return;
                     if (eventId == NVE_APPLE_VIDEO_EVENT_PROGRESS) {
                       const uint32_t words[4] = {
                           static_cast<uint32_t>(posMs & 0xFFFFFFFFu),
                           static_cast<uint32_t>((posMs >> 32u) & 0xFFFFFFFFu),
                           static_cast<uint32_t>(durMs & 0xFFFFFFFFu),
                           static_cast<uint32_t>((durMs >> 32u) & 0xFFFFFFFFu),
                       };
                       [strongHost dispatchTableEvent:eventId
                                             forTable:NVE_TABLE_VIDEO_PLAYER_KEY
                                               nodeId:nodeId
                                                flags:0u
                                              payload:words
                                         payloadCount:4u
                                                bytes:nil];
                     } else if (eventId == NVE_APPLE_VIDEO_EVENT_ERROR) {
                       NSData *utf8 = [(errorText ?: @"Video playback failed") dataUsingEncoding:NSUTF8StringEncoding];
                       [strongHost dispatchTableEvent:eventId
                                             forTable:NVE_TABLE_VIDEO_PLAYER_KEY
                                               nodeId:nodeId
                                                flags:NVE_EVENT_FLAG_UTF8_BYTES
                                              payload:nullptr
                                         payloadCount:0u
                                                bytes:utf8];
                     } else {
                       [strongHost dispatchTableEvent:eventId
                                             forTable:NVE_TABLE_VIDEO_PLAYER_KEY
                                               nodeId:nodeId
                                                flags:0u
                                              payload:nullptr
                                         payloadCount:0u
                                                bytes:nil];
                     }
                   }];
}

- (void)applyVideoProps:(const nve::video::apple::VideoPlayerProps &)props {
  [self applySourceUri:nve::apple::nsstring_from_utf8_or_empty(props.source_uri)
              autoplay:props.autoplay ? YES : NO
                 muted:props.muted ? YES : NO
               looping:props.looping ? YES : NO
              controls:props.controls ? YES : NO];
}

- (BOOL)dispatchVideoCommand:(const nve::video::apple::VideoPlayerCommand &)cmd {
  return [self dispatchCommandKind:static_cast<NveAppleVideoCommandKind>(cmd.kind)
                            seekMs:cmd.seek_ms
                            volume:cmd.volume];
}

@end

namespace nve::video::apple {

namespace {

class VideoTablePlugin final : public nve::apple::TablePlugin {
 public:
  uint64_t table_key() const noexcept override { return NVE_TABLE_VIDEO_PLAYER_KEY; }

  void bind(const nve::host::SceneReader &scene) noexcept override {
    table_.bind(scene, NVE_TABLE_VIDEO_PLAYER_DESC);
  }

  bool matches(uint32_t node_index) const noexcept override { return table_.has(node_index); }

  NvePlatformView *_Nullable create_view(const nve::apple::TablePluginContext &ctx) override {
    (void)ctx;
    return [[NveAppleVideoPlayerView alloc] initWithFrame:CGRectZero];
  }

  void update_view(NvePlatformView *_Nonnull view, const nve::apple::TablePluginContext &ctx) override {
    if (![view isKindOfClass:[NveAppleVideoPlayerView class]]) return;
    NveAppleVideoPlayerView *playerView = (NveAppleVideoPlayerView *)view;
    const nve::host::RowRef row = table_.at(ctx.node_index);
    const uint32_t eventMask = row.events(NVE_TABLE_VIDEO_PLAYER_EVENTS_WORD);
    [playerView configureEventHost:ctx.host nodeId:ctx.node_id eventMask:eventMask];
    VideoPlayerProps props{};
    props.source_uri = row.str(NVE_TABLE_VIDEO_PLAYER_SOURCE_URI, *ctx.scene);
    props.autoplay = row.boolean(NVE_TABLE_VIDEO_PLAYER_AUTOPLAY);
    props.muted = row.boolean(NVE_TABLE_VIDEO_PLAYER_MUTED);
    props.looping = row.boolean(NVE_TABLE_VIDEO_PLAYER_LOOPING);
    props.controls = row.boolean(NVE_TABLE_VIDEO_PLAYER_CONTROLS);
    [playerView applyVideoProps:props];
  }

  bool handle_command(NvePlatformView *_Nonnull view,
                      uint32_t op,
                      std::span<const uint8_t> payload,
                      const nve::apple::TablePluginContext &ctx) override {
    (void)ctx;
    if (![view isKindOfClass:[NveAppleVideoPlayerView class]]) return false;
    const std::optional<VideoPlayerCommand> cmd = decode_video_command(op, payload);
    if (!cmd) return false;
    return [(NveAppleVideoPlayerView *)view dispatchVideoCommand:*cmd] ? true : false;
  }

  void destroy_view(NvePlatformView *_Nonnull view, uint32_t node_id) override {
    (void)node_id;
    if ([view isKindOfClass:[NveAppleVideoPlayerView class]]) {
      [(NveAppleVideoPlayerView *)view stopAndCleanup];
    }
  }

 private:
  nve::host::BoundTable table_;
};

}  // namespace

std::shared_ptr<nve::apple::TablePlugin> make_video_table_plugin() {
  return std::make_shared<VideoTablePlugin>();
}

}  // namespace nve::video::apple

#endif
