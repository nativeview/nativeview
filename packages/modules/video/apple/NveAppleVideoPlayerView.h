#pragma once

#import "nve_video_apple_core.h"

#if !TARGET_OS_WATCH
#import "NveAppleTablePlugin.h"

#include <cstdint>
#include <memory>
#include <optional>
#include <span>
#include <string_view>

namespace nve::video::apple {

struct VideoPlayerProps {
  std::string_view source_uri;
  bool autoplay{false};
  bool muted{false};
  bool looping{false};
  bool controls{true};
};

enum class VideoPlayerCommandKind : uint32_t {
  Play = NVE_APPLE_VIDEO_CMD_PLAY,
  Pause = NVE_APPLE_VIDEO_CMD_PAUSE,
  SeekMs = NVE_APPLE_VIDEO_CMD_SEEK_MS,
  SetVolume = NVE_APPLE_VIDEO_CMD_SET_VOLUME,
};

struct VideoPlayerCommand {
  VideoPlayerCommandKind kind{VideoPlayerCommandKind::Play};
  uint64_t seek_ms{0};
  float volume{1.0f};
};

/// Returns `true` if `uri` uses a safe media scheme (`https://`, `http://`, or `file://`).
bool is_safe_apple_media_uri(std::string_view uri) noexcept;

/// Converts finite non-negative seconds to milliseconds, clamping safely below `2^64` before cast.
uint64_t seconds_to_clamped_ms(double sec) noexcept;

/// Decodes a compact LE `NveTableCommand` payload matching `nve_video::VideoPlayerCommand`.
std::optional<VideoPlayerCommand> decode_video_command(uint32_t op,
                                                       std::span<const uint8_t> payload) noexcept;

/// Returns a `TablePlugin` binding `nve.video_player` (`NVE_TABLE_VIDEO_PLAYER_DESC`) to
/// `NveAppleVideoPlayerView` via `nve::host::BoundTable`.
std::shared_ptr<nve::apple::TablePlugin> make_video_table_plugin();

}  // namespace nve::video::apple

NS_ASSUME_NONNULL_BEGIN

@interface NveAppleVideoPlayerView (NveCxxBridge)
- (void)configureEventHost:(nullable NveAppleComponentHost *)host
                    nodeId:(uint32_t)nodeId
                 eventMask:(uint32_t)eventMask;
- (void)applyVideoProps:(const nve::video::apple::VideoPlayerProps &)props;
- (BOOL)dispatchVideoCommand:(const nve::video::apple::VideoPlayerCommand &)cmd;
@end

NS_ASSUME_NONNULL_END
#endif
