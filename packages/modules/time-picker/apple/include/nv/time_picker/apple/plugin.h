#pragma once

#import <nv/apple/table_plugin.h>
#include <nv/time_picker/nv_time_picker_tables.generated.h>

#include <cstdint>
#include <memory>
#include <optional>
#include <string_view>

#ifdef __cplusplus
namespace nv::time_picker::apple {

/// Decoded `nv.time_picker` + core disabled state applied to a native Apple time picker
/// (`NSDatePicker` on macOS, `UIDatePicker` on iOS). Times are seconds since midnight
/// (`0..=86_399`, `-1` = unset/unbounded).
struct TimePickerProps {
  int32_t value{-1};
  int32_t min{-1};
  int32_t max{-1};
  uint32_t step_seconds{60u};
  bool use_24h{false};
  bool disabled{false};
  std::string_view placeholder;
  std::string_view label;
  std::optional<uint32_t> tint{std::nullopt};
};

/// Returns an opt-in `NativeViewComponent` realizing `nv.time_picker` (`NV_TABLE_TIME_PICKER_DESC`)
/// with a real `NSDatePicker` (AppKit) or `UIDatePicker` (UIKit) anchored on a fixed UTC Gregorian
/// reference date (zero DST drift) when the node has no visual children, dispatching
/// `TimePickerEvent::Change` with the clamped seconds-since-midnight payload in `payload[0]`.
/// When visual children exist (excluding `display: none`), mounts an `NvAppleContainerView` so
/// custom children are never swallowed.
std::shared_ptr<nv::apple::NativeViewComponent> make_time_picker_view_component();
bool measure_time_picker_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept;

}  // namespace nv::time_picker::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::time_picker::apple::make_time_picker_view_component, NV_TABLE_TIME_PICKER_KEY,
                            &nv::apple::leaf_measure_c_thunk<&nv::time_picker::apple::measure_time_picker_leaf>)
#endif
