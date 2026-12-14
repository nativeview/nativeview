#pragma once

#import <nv/apple/table_plugin.h>
#include <nv/select/nv_select_tables.generated.h>

#include <cstdint>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

#ifdef __cplusplus
namespace nv::select::apple {

/// One decoded option entry from `nv.res.select_options`.
struct SelectOption {
  std::string value;
  std::string label;
  bool disabled{false};
};

/// Decoded `nv.select` + core disabled state applied to a native Apple select (`NSPopUpButton`/`UIButton`+`UIMenu`).
struct SelectProps {
  std::vector<SelectOption> options;
  int32_t selected_index{-1};
  std::string_view placeholder;
  bool disabled{false};
  std::string_view label;
  std::optional<uint32_t> tint{std::nullopt};
};

/// Returns an opt-in `NativeViewComponent` realizing `nv.select` (`NV_TABLE_SELECT_DESC`) with a
/// real `NSPopUpButton` (AppKit) or `UIButton` backed by `UIMenu` (UIKit) when the node has no
/// visual children, dispatching `SelectEvent::Change` with the selected option index in `payload[0]`.
/// When visual children exist (excluding `display: none`), mounts an `NvAppleContainerView` so
/// custom select children are never swallowed.
std::shared_ptr<nv::apple::NativeViewComponent> make_select_view_component();
bool measure_select_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept;

}  // namespace nv::select::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::select::apple::make_select_view_component, NV_TABLE_SELECT_KEY,
                            &nv::apple::leaf_measure_c_thunk<&nv::select::apple::measure_select_leaf>)
#endif
