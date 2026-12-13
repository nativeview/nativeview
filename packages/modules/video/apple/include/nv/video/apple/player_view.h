#pragma once

#import "nv/video/apple/core.h"

#if !TARGET_OS_WATCH
#import <nv/apple/table_plugin.h>
#include <nv/video/nv_video_tables.generated.h>

#include <cstdint>
#include <memory>
#include <string_view>

namespace nv::video::apple {

/// Returns `true` if `uri` uses a safe media scheme (`https://`, `http://`, or `file://`).
bool is_safe_apple_media_uri(std::string_view uri) noexcept;

/// Converts finite non-negative seconds to milliseconds, clamping safely below `2^64` before cast.
uint64_t seconds_to_clamped_ms(double sec) noexcept;

/// Returns a slim presentation-only `NativeViewComponent` (0 commands, 0 table events) binding
/// `nv.video_player` (`NV_TABLE_VIDEO_PLAYER_DESC`) to `NvAppleVideoPlayerView` by `session_id`.
std::shared_ptr<nv::apple::NativeViewComponent> make_video_table_plugin(
    NvVideoAppleRegistryRef _Nullable registry = nullptr);

}  // namespace nv::video::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::video::apple::make_video_table_plugin, NV_TABLE_VIDEO_PLAYER_KEY, nullptr)
#endif
