#pragma once

#if defined(NV_ENABLE_E2E_PROBE) && NV_ENABLE_E2E_PROBE

#import <UIKit/UIKit.h>
#include <string>

namespace nv::ios::e2e {

/// Runs the live iOS Simulator UIKit verification for `packages/modules/native-component/apple`.
bool run_native_component_uikit_probe(UIWindow *window,
                                      bool &outEnabled,
                                      std::string &outFailReason) noexcept;

}  // namespace nv::ios::e2e

#endif
