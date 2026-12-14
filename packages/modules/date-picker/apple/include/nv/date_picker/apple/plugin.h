#pragma once

#import <nv/apple/table_plugin.h>
#include <nv/date_picker/nv_date_picker_tables.generated.h>

#include <cstdint>
#include <memory>
#include <optional>
#include <string_view>

#ifdef __cplusplus
namespace nv::date_picker::apple {

/// Decoded `nv.date_picker` + core disabled state applied to a native Apple date picker
/// (`NSDatePicker`/`UIDatePicker`). Dates are packed civil `YYYYMMDD` (`0` = unset/unbounded).
struct DatePickerProps {
  int32_t value{0};
  int32_t min{0};
  int32_t max{0};
  bool disabled{false};
  std::string_view placeholder;
  std::string_view label;
  std::optional<uint32_t> tint{std::nullopt};
};

/// Returns an opt-in `NativeViewComponent` realizing `nv.date_picker` (`NV_TABLE_DATE_PICKER_DESC`)
/// with a real `NSDatePicker` (AppKit) or `UIDatePicker` (UIKit) using an explicit UTC Gregorian
/// calendar when the node has no visual children, dispatching `DatePickerEvent::Change` with the
/// clamped packed `YYYYMMDD` civil date in `payload[0]`. When visual children exist (excluding
/// `display: none`), mounts an `NvAppleContainerView` so custom children are never swallowed.
std::shared_ptr<nv::apple::NativeViewComponent> make_date_picker_view_component();
bool measure_date_picker_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept;

}  // namespace nv::date_picker::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::date_picker::apple::make_date_picker_view_component, NV_TABLE_DATE_PICKER_KEY,
                            &nv::apple::leaf_measure_c_thunk<&nv::date_picker::apple::measure_date_picker_leaf>)
#endif
