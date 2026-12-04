#pragma once

#import "nve_video_apple_core.h"

#if !TARGET_OS_WATCH
#import "NveAppleTablePlugin.h"

#include <cstdint>
#include <memory>
#include <string_view>

namespace nve::video::apple {

/// Returns `true` if `uri` uses a safe media scheme (`https://`, `http://`, or `file://`).
bool is_safe_apple_media_uri(std::string_view uri) noexcept;

/// Converts finite non-negative seconds to milliseconds, clamping safely below `2^64` before cast.
uint64_t seconds_to_clamped_ms(double sec) noexcept;

/// Returns a slim presentation-only `NativeViewComponent` (0 commands, 0 table events) binding
/// `nve.video_player` (`NVE_TABLE_VIDEO_PLAYER_DESC`) to `NveAppleVideoPlayerView` by `session_id`.
std::shared_ptr<nve::apple::NativeViewComponent> make_video_table_plugin(
    NveVideoAppleRegistryRef _Nullable registry = nullptr);

}  // namespace nve::video::apple
#endif
