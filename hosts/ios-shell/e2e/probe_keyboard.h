#pragma once

#if defined(NV_ENABLE_E2E_PROBE) && NV_ENABLE_E2E_PROBE

#import <UIKit/UIKit.h>
#include <string>

namespace nv::ios::e2e {

/// Checks that a field stays above the keyboard, in lists and pages in each other. Leaves the reason in `outFailReason`.
bool run_keyboard_probe(UIWindow *window, std::string &outFailReason);

}  // namespace nv::ios::e2e

#endif
