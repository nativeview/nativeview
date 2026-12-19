#pragma once

#import "nv/lottie/apple/core.h"

#if !TARGET_OS_WATCH
#import <nv/apple/table_plugin.h>
#include <nv/lottie/nv_lottie_policy.generated.h>
#include <nv/lottie/nv_lottie_tables.generated.h>
#endif

#include <memory>

namespace nv::lottie::apple {

#if !TARGET_OS_WATCH
/// Returns a `NativeViewComponent` binding `nv.lottie` (`NV_TABLE_LOTTIE_DESC`) to
/// `NvAppleLottieView` (CoreGraphics vector renderer with on-demand `CADisplayLink`/`CVDisplayLink`).
std::shared_ptr<nv::apple::NativeViewComponent> make_lottie_table_plugin();
#endif

}  // namespace nv::lottie::apple

#if !TARGET_OS_WATCH
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::lottie::apple::make_lottie_table_plugin, NV_TABLE_LOTTIE_KEY, nullptr)
#endif
