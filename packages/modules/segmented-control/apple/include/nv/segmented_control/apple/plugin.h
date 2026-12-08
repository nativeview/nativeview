#pragma once

#import <nv/apple/table_plugin.h>

#include <cstdint>
#include <memory>
#include <optional>
#include <string_view>

#ifdef __cplusplus
namespace nv::segmented_control::apple {

/// One zero-copy decoded segment entry from `nv.res.segmented_options`.
struct SegmentOptionSlice {
  std::string_view value;
  std::string_view label;
  bool disabled{false};
};

/// Decoded `nv.segmented_control` + core disabled state applied to a native Apple segmented
/// control (`NSSegmentedControl`/`UISegmentedControl`).
struct SegmentedControlProps {
  int32_t selected_index{-1};
  bool disabled{false};
  std::string_view label;
  std::optional<uint32_t> tint{std::nullopt};
};

/// Returns an opt-in `NativeViewComponent` realizing `nv.segmented_control`
/// (`NV_TABLE_SEGMENTED_CONTROL_DESC`) with a real `NSSegmentedControl` (AppKit) or
/// `UISegmentedControl` (UIKit) when the node has no visual children, dispatching
/// `SegmentedControlEvent::Change` with the selected segment index in `payload[0]`. When visual
/// children exist (excluding `display: none`), mounts an `NvAppleContainerView` so custom
/// children are never swallowed.
std::shared_ptr<nv::apple::NativeViewComponent> make_segmented_control_view_component();

}  // namespace nv::segmented_control::apple
#endif
