#pragma once

#import <nv/apple/table_plugin.h>
#include <nv/select/nv_select_tables.generated.h>

#include <memory>

#ifdef __cplusplus
namespace nv::select::apple {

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
