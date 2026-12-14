#pragma once

#import <nv/apple/table_plugin.h>
#include <nv/checkbox/nv_checkbox_tables.generated.h>

#include <cstdint>
#include <memory>
#include <optional>
#include <string_view>

#ifdef __cplusplus
namespace nv::checkbox::apple {

/// Decoded `nv.checkbox` + core disabled state applied to a native Apple checkbox (`NSButton`/`UIButton`).
struct CheckboxProps {
  std::string_view label;
  uint8_t state{0u};
  bool disabled{false};
  std::optional<uint32_t> tint{std::nullopt};
};

/// Returns an opt-in `NativeViewComponent` realizing `nv.checkbox` (`NV_TABLE_CHECKBOX_DESC`) with a
/// real `NSButton` (`NSButtonTypeSwitch`, `allowsMixedState = YES`) on AppKit or an SF-Symbol-backed
/// `UIButton` on UIKit when the node has no visual children, dispatching `InteractionEvent::Press`
/// on user activation. When visual children exist (excluding `display: none`), mounts an interactive
/// `NvAppleContainerView` so custom checkbox children are never swallowed.
std::shared_ptr<nv::apple::NativeViewComponent> make_checkbox_view_component();
bool measure_checkbox_leaf(const NvLeafMeasureInput &input, float &out_w, float &out_h) noexcept;

}  // namespace nv::checkbox::apple
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::checkbox::apple::make_checkbox_view_component, NV_TABLE_CHECKBOX_KEY,
                            &nv::apple::leaf_measure_c_thunk<&nv::checkbox::apple::measure_checkbox_leaf>)
#endif
