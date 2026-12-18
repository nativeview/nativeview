#pragma once

#import "nv/glass/apple/core.h"

#if !TARGET_OS_WATCH
#import <nv/apple/table_plugin.h>
#include <nv/glass/nv_glass_policy.generated.h>
#include <nv/glass/nv_glass_tables.generated.h>
#endif

#include <memory>

namespace nv::glass::apple {

#if !TARGET_OS_WATCH
/// Returns a `NativeViewComponent` binding `nv.glass` (`NV_TABLE_GLASS_DESC`) to
/// `NvAppleGlassSurfaceView` (`UIGlassEffect` / `UIGlassContainerEffect` on iOS 26+,
/// `NSGlassEffectView` / `NSGlassEffectContainerView` on macOS 26+, with frosted+rim fallback on
/// older OS versions).
std::shared_ptr<nv::apple::NativeViewComponent> make_glass_table_plugin();
#endif

}  // namespace nv::glass::apple

#if !TARGET_OS_WATCH
NV_APPLE_DEFINE_LAZY_PLUGIN(nv::glass::apple::make_glass_table_plugin, NV_TABLE_GLASS_KEY, nullptr)
#endif
